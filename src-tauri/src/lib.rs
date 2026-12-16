//! ToLive 桌面壳。
//!
//! M2.6:源目录/导出目录/导出参数全部持久化于 `~/.tolive/settings.json`,
//! 源目录跨模式共用(快速 = 人工精选)。快速模式 = 选目录 → 一键导出:
//! 导出命令自带增量扫描(不依赖先点扫描,缩略条仅素材库展示用)。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::lan::{LanEvent, LanHub};
use tolive_core::db::{fnv1a_hex, tolive_home, Library, MediaRecord};
use tolive_core::probes::{LumaProbe, SharpnessProbe};
use tolive_core::settings::Settings;
use tolive_core::sidecar::{self, Sidecar, SidecarFlag};
use tolive_core::{
    pick, quick_pick, Cliplet, CountMode, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64,
};
use tolive_mp::ffmpeg::{
    cut_window, extract_cover, extract_filmstrip, extract_poster, probe_duration, probe_video,
    FfLumaProbe, FfSharpnessProbe,
};
use tolive_mp::{attach_vivo_uuid_box, compose_vivo_cover, livephoto_id};

const RNG_SEED: u64 = 0x546F_4C69_7665_0001; // 固定种子:同参数导出可复现

/// 导出进行中:后台缩略补齐见到此标志即收工让路(D26),余量由前端在导出后重新触发
static EXPORT_BUSY: AtomicBool = AtomicBool::new(false);

/// 局域网发送进行中(D39):同一时刻只允许一个发送任务
static SEND_BUSY: AtomicBool = AtomicBool::new(false);

/// D39 局域网发送:全局 hub(启动即建,token 随 settings 持久)
pub struct LanState {
    pub hub: Arc<LanHub>,
}

/// 库视图卡片(单封面,Concat media-bin 同款;poster 为空 = 封面未就绪)
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaCard {
    id: i64,
    path: String,
    filename: String,
    duration: f64,
    lrf: bool,
    poster: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    done: usize,
    total: usize,
    filename: String,
    /// 相位标识:"analyze" 分析中 / "export" 导出中
    phase: String,
}

pub mod lan;

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    ok: usize,
    failed: Vec<String>,
    output_dir: String,
    /// 本次导出新落的成品记录 id(D39 自动发送用)
    new_ids: Vec<i64>,
}

/// 增量扫描的产物(不含缩略,导出/计划用)
#[derive(Clone)]
struct ScannedMedia {
    id: i64,
    path: String,
    filename: String,
    duration: f64,
}

/// 递归扫描深度上限:选中目录为第 0 层,DJI 整卡拷贝的 DJI/100MEDIA 在第 2 层
const SCAN_MAX_DEPTH: usize = 3;

/// 枚举目录下的 .mp4(深度 ≤3 可选递归,跳过隐藏与符号链接目录;D28)
fn list_mp4s(dir: &str, recursive: bool) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    walk_mp4s(Path::new(dir), 0, recursive, &mut out);
    out.sort();
    Ok(out)
}

fn walk_mp4s(dir: &Path, depth: usize, recursive: bool, out: &mut Vec<PathBuf>) {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        // 无权限/被占用的子目录跳过,不让单个目录拖死整库
        Err(_) => return,
    };
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if recursive
                && depth + 1 < SCAN_MAX_DEPTH
                && !name.starts_with('.')
                && !ft.is_symlink()
            {
                walk_mp4s(&p, depth + 1, recursive, out);
            }
        } else if p
            .extension()
            .map(|e| e.eq_ignore_ascii_case("mp4"))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

/// 同目录同名 .LRF 代理(数据勘察:LRF 与正片帧级对齐)
fn find_lrf(src: &Path) -> Option<PathBuf> {
    let stem = src.file_stem()?.to_string_lossy().into_owned();
    let lrf = src.parent()?.join(format!("{stem}.LRF"));
    lrf.exists().then_some(lrf)
}

fn mtime_secs(p: &Path) -> i64 {
    p.metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn list_thumb_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().map(|x| x == "jpg").unwrap_or(false))
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// 扫描计划:path + size + mtime 命中即复用(不再 ffprobe,D14),余下待探测
fn scan_plan(
    db: &Library,
    dir: &str,
) -> Result<(Vec<ScannedMedia>, Vec<PathBuf>, String), String> {
    let files = list_mp4s(dir, Settings::load().recursive_scan)?;
    let dir_hash = fnv1a_hex(&format!("dir|{dir}"));
    let mut reused: Vec<ScannedMedia> = Vec::new();
    let mut to_probe: Vec<PathBuf> = Vec::new();
    for p in &files {
        let path_str = p.to_string_lossy().into_owned();
        if let Some(r) = db.find_media(&path_str)?
            && r.size == p.metadata().map(|m| m.len() as i64).unwrap_or(0)
            && r.mtime == mtime_secs(p)
            && r.duration > 0.0
        {
            reused.push(ScannedMedia {
                id: r.id,
                path: path_str,
                filename: r.filename,
                duration: r.duration,
            });
            continue;
        }
        to_probe.push(p.clone());
    }
    Ok((reused, to_probe, dir_hash))
}

/// 并行 ffprobe 新文件(8 线程,仅元数据):每收一份先落库再回调,
/// scan_dir 借此探测即上屏(D28);返回值按路径排序,作权威列表。
fn probe_new(
    db: &Library,
    to_probe: Vec<PathBuf>,
    dir_hash: &str,
    mut on_each: impl FnMut(&ScannedMedia),
) -> Result<Vec<ScannedMedia>, String> {
    let (tx, rx) = std::sync::mpsc::channel::<(PathBuf, String, f64, Option<String>)>();
    std::thread::scope(|s| {
        let chunk = to_probe.len().div_ceil(8).max(1);
        for c in to_probe.chunks(chunk) {
            let tx = tx.clone();
            s.spawn(move || {
                for p in c {
                    let duration = probe_duration(p).unwrap_or(0.0);
                    let lrf = find_lrf(p).map(|x| x.to_string_lossy().into_owned());
                    let _ = tx.send((
                        p.clone(),
                        p.file_name().unwrap().to_string_lossy().into_owned(),
                        duration,
                        lrf,
                    ));
                }
            });
        }
        drop(tx);
        let mut out = Vec::new();
        for (p, filename, duration, lrf) in rx {
            let path_str = p.to_string_lossy().into_owned();
            let rec = MediaRecord {
                path: path_str.clone(),
                dir_hash: dir_hash.to_string(),
                size: p.metadata().map(|m| m.len() as i64).unwrap_or(0),
                mtime: mtime_secs(&p),
                filename: filename.clone(),
                duration,
                lrf_path: lrf,
                scan_state: 2,
                ..Default::default()
            };
            let id = db.upsert_media(&rec)?;
            let sm = ScannedMedia {
                id,
                path: path_str,
                filename,
                duration,
            };
            on_each(&sm);
            out.push(sm);
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    })
}

/// DB 记录 → 库卡片:封面从磁盘缓存读,缺失为空串待 gen_posters 补齐(D27)
fn media_card(db: &Library, r: &ScannedMedia) -> Result<MediaCard, String> {
    let poster = db
        .find_media(&r.path)?
        .and_then(|m| m.thumb_dir)
        .map(|td| Path::new(&td).join("poster.jpg"))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(MediaCard {
        id: r.id,
        path: r.path.clone(),
        filename: r.filename.clone(),
        duration: r.duration,
        lrf: find_lrf(Path::new(&r.path)).is_some(),
        poster,
    })
}

fn quick_params() -> QuickParams {
    let s = Settings::load();
    QuickParams {
        window_w: s.window_w,
        jitter: s.jitter,
        mode: if s.by_length {
            CountMode::ByLength { max_n: s.max_n }
        } else {
            CountMode::Fixed3
        },
        skip_black: s.skip_black,
        find_sharpest: s.find_sharpest,
    }
}

/// 待生成缩略条的任务
struct PosterJob {
    id: i64,
    path: String,
    filename: String,
    source: PathBuf,
    root: PathBuf,
    at: f64,
}

/// 素材库扫描:增量 + 渐进上屏(D28)——复用记录与探测完成的新文件都即时发
/// scan-card,前端网格边扫边长;命令返回值仍为完整排序列表,作权威收口。
/// 不生成封面——快速模式不等预览(D18),封面由 gen_posters 后台补齐(D27)。
#[tauri::command]
async fn scan_dir(app: AppHandle, dir: String) -> Result<Vec<MediaCard>, String> {
    if dir.is_empty() {
        return Err("请先选择源目录".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let db = Library::open()?;
        let (reused, to_probe, dir_hash) = scan_plan(&db, &dir)?;
        let total = reused.len() + to_probe.len();
        if total == 0 {
            return Ok(vec![]);
        }
        let mut cards: Vec<MediaCard> = Vec::with_capacity(total);
        let mut done = 0usize;
        // 复用记录:元数据在库里,即时上屏
        for r in &reused {
            done += 1;
            let _ = app.emit(
                "scan-progress",
                Progress { done, total, filename: r.filename.clone(), phase: "".into() },
            );
            let card = media_card(&db, r)?;
            let _ = app.emit("scan-card", card.clone());
            cards.push(card);
        }
        // 新文件:探测一份、上屏一份(缓存键含 size|mtime,刚探测者必无封面)
        probe_new(&db, to_probe, &dir_hash, |sm| {
            done += 1;
            let _ = app.emit(
                "scan-progress",
                Progress { done, total, filename: sm.filename.clone(), phase: "".into() },
            );
            let card = MediaCard {
                id: sm.id,
                path: sm.path.clone(),
                filename: sm.filename.clone(),
                duration: sm.duration,
                lrf: find_lrf(Path::new(&sm.path)).is_some(),
                poster: String::new(),
            };
            let _ = app.emit("scan-card", card.clone());
            cards.push(card);
        })?;
        cards.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(cards)
    })
    .await
    .map_err(|e| format!("扫描线程失败:{e}"))?
}

/// 拖入解析(D28,Concat DropHandler 同款):任一为目录→取第一个;
/// 全为文件→最近共同父目录。库是单 srcDir 中心制,落点必须收敛为一个目录。
#[tauri::command]
async fn resolve_drop(paths: Vec<String>) -> Result<String, String> {
    if paths.is_empty() {
        return Err("拖入内容为空".into());
    }
    for p in &paths {
        if Path::new(p).is_dir() {
            return Ok(p.clone());
        }
    }
    common_parent(&paths)
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| "无法确定拖入文件的共同目录".into())
}

/// 多文件的最近共同父目录(盘符大小写不敏感;无交集收敛到根仍不满足则 None)
fn common_parent(paths: &[String]) -> Option<PathBuf> {
    let norm = |p: &Path| p.to_string_lossy().into_owned().to_lowercase();
    let mut cur = Path::new(&paths[0]).parent()?.to_path_buf();
    loop {
        let base = norm(&cur);
        let sep = std::path::MAIN_SEPARATOR;
        let covered = paths.iter().all(|p| {
            let n = norm(Path::new(p));
            if base.ends_with(sep) {
                n.starts_with(base.as_str())
            } else {
                n == base || n.starts_with(format!("{base}{sep}").as_str())
            }
        });
        if covered {
            return Some(cur);
        }
        cur = cur.parent()?.to_path_buf();
    }
}

#[cfg(test)]
mod drop_tests {
    use super::common_parent;

    #[test]
    fn same_dir() {
        let ps = vec!["d:\\v\\a.mp4".into(), "d:\\v\\b.mp4".into()];
        assert_eq!(common_parent(&ps).unwrap(), std::path::Path::new("d:\\v"));
    }

    #[test]
    fn nested() {
        let ps = vec!["d:\\v\\sub\\a.mp4".into(), "d:\\v\\b.mp4".into()];
        assert_eq!(common_parent(&ps).unwrap(), std::path::Path::new("d:\\v"));
    }

    #[test]
    fn prefix_lookalike_not_parent() {
        // d:\v2 不是 d:\v 的子目录,共同父应上溯到 d:\
        let ps = vec!["d:\\v\\a.mp4".into(), "d:\\v2\\b.mp4".into()];
        assert_eq!(common_parent(&ps).unwrap(), std::path::Path::new("d:\\"));
    }

    #[test]
    fn different_drives_none() {
        let ps = vec!["d:\\v\\a.mp4".into(), "e:\\w\\b.mp4".into()];
        assert!(common_parent(&ps).is_none());
    }
}

/// poster-ready 事件载荷:某素材的封面就绪
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PosterReady {
    path: String,
    poster: String,
}

/// 后台补齐单帧封面(D27,Concat media-poster 同款):4 路并发、逐文件发
/// poster-ready 事件。每文件仅一次 seek+单帧解码,不再有胶片条的整片解码;
/// 缓存键与时间轴条同源(path|size|mtime),文件替换自然失效。导出让路照 D26。
#[tauri::command]
async fn gen_posters(app: AppHandle, dir: String) -> Result<usize, String> {
    if dir.is_empty() {
        return Ok(0);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let db = Library::open()?;
        let (mut records, to_probe, dir_hash) = scan_plan(&db, &dir)?;
        records.extend(probe_new(&db, to_probe, &dir_hash, |_| {})?);
        let jobs: Vec<PosterJob> = records
            .iter()
            .filter_map(|r| {
                if r.duration <= 0.0 {
                    return None;
                }
                let key = fnv1a_hex(&format!(
                    "{}|{}|{}",
                    r.path,
                    Path::new(&r.path).metadata().map(|m| m.len()).unwrap_or(0),
                    mtime_secs(Path::new(&r.path))
                ));
                let root = tolive_home().join("thumbs").join(key);
                if root.join("poster.jpg").is_file() {
                    return None;
                }
                let lrf = find_lrf(Path::new(&r.path));
                let source = lrf.clone().unwrap_or_else(|| PathBuf::from(&r.path));
                // 取帧时刻 min(0.25T, 2s):跳过片头黑场,又足够靠前快速到达(Concat poster_instant)
                Some(PosterJob {
                    id: r.id,
                    path: r.path.clone(),
                    filename: r.filename.clone(),
                    source,
                    root,
                    at: (r.duration * 0.25).min(2.0),
                })
            })
            .collect();
        if jobs.is_empty() {
            return Ok(0);
        }
        let ok = AtomicUsize::new(0);
        let results: Mutex<Vec<(i64, String, PathBuf)>> = Mutex::new(Vec::new());
        let warnings: Mutex<Vec<String>> = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            let chunk = jobs.len().div_ceil(4).max(1);
            let ok_ref = &ok;
            let results_ref = &results;
            let warnings_ref = &warnings;
            jobs.chunks(chunk).for_each(|job_chunk| {
                s.spawn(move || {
                    for j in job_chunk {
                        // D26:导出让路 —— 忙标志置位即收工,余量由前端导出完成后重新触发
                        if EXPORT_BUSY.load(Ordering::SeqCst) {
                            break;
                        }
                        match extract_poster(&j.source, &j.root, j.at) {
                            Ok(poster) => {
                                ok_ref.fetch_add(1, Ordering::Relaxed);
                                results_ref
                                    .lock()
                                    .unwrap()
                                    .push((j.id, j.path.clone(), poster));
                            }
                            Err(e) => warnings_ref
                                .lock()
                                .unwrap()
                                .push(format!("封面生成失败({}):{e}", j.filename)),
                        }
                    }
                });
            });
        });
        // worker 不碰 SQLite(Connection 非 Sync);落库与事件由协调线程完成
        for (id, path, poster) in results.into_inner().unwrap_or_default() {
            let dir = poster
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            db.set_thumb_dir(id, &dir)?;
            let _ = app.emit(
                "poster-ready",
                PosterReady {
                    path,
                    poster: poster.to_string_lossy().into_owned(),
                },
            );
        }
        for w in warnings.into_inner().unwrap_or_default() {
            let _ = app.emit("scan-warning", w);
        }
        Ok(ok.load(Ordering::Relaxed))
    })
    .await
    .map_err(|e| format!("封面线程失败:{e}"))?
}

/// 精选页高密度时间轴条(D21):间隔 ≥2s、总数 ≤240 帧,缓存 thumbs/<key>/tl/。
/// 与库卡片胶片条(≤16 张)分开;只解码关键帧,45 分钟长片也能秒级出图。
#[tauri::command]
async fn gen_tl_strip(src: String, duration: f64) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if duration <= 0.0 {
            return Err("时长非法".into());
        }
        let main = PathBuf::from(&src);
        let source = find_lrf(&main).unwrap_or_else(|| main.clone());
        // 缓存键与 generate_thumbs 同源:主文件 path|size|mtime
        let size = std::fs::metadata(&main).map(|m| m.len()).unwrap_or(0);
        let key = fnv1a_hex(&format!(
            "{}|{}|{}",
            main.to_string_lossy(),
            size,
            mtime_secs(&main)
        ));
        let dir = tolive_home().join("thumbs").join(key).join("tl");
        let step = ((duration / 240.0).ceil() as i64).max(2);
        let count = ((duration / step as f64).ceil() as usize).clamp(4, 240);
        let cached = list_thumb_files(&dir);
        if cached.len() + 2 >= count {
            return Ok(cached);
        }
        let paths = extract_filmstrip(&source, count, &dir, duration, true)?;
        Ok(paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect())
    })
    .await
    .map_err(|e| format!("时间轴条线程失败:{e}"))?
}

#[tauri::command]
async fn export_quick(app: AppHandle) -> Result<ExportReport, String> {
    EXPORT_BUSY.store(true, Ordering::SeqCst);
    let app2 = app.clone();
    let r = tauri::async_runtime::spawn_blocking(move || run_export(app2)).await;
    EXPORT_BUSY.store(false, Ordering::SeqCst);
    let report = r.map_err(|e| format!("导出线程失败:{e}"))??;
    maybe_auto_send(&app, &report);
    Ok(report)
}

/// D39 导出后自动发送:开关开时把本次新落的成品对推给已连接手机。
/// 失败只记 stderr,不影响导出结果本身。
fn maybe_auto_send(app: &AppHandle, report: &ExportReport) {
    if report.new_ids.is_empty() || !Settings::load().auto_send {
        return;
    }
    let hub = match app.try_state::<LanState>() {
        Some(st) => st.hub.clone(),
        None => return,
    };
    let ids = report.new_ids.clone();
    tauri::async_runtime::spawn(async move {
        match pairs_for_ids(&ids) {
            Ok(pairs) => {
                if let Err(e) = lan::send_pairs(&hub, pairs).await {
                    eprintln!("自动发送失败:{e}");
                }
            }
            Err(e) => eprintln!("自动发送:回查导出记录失败:{e}"),
        }
    });
}

/// 按 cliplet 记录 id 装配待发送文件对(export_path = .jpg 路径,同名 .mp4)
fn pairs_for_ids(ids: &[i64]) -> Result<Vec<lan::SendPair>, String> {
    let db = Library::open()?;
    let rows = db.recent_exports(1000)?;
    let mut pairs = Vec::new();
    for id in ids {
        if let Some(row) = rows.iter().find(|r| r.id == *id) {
            let jpg = PathBuf::from(&row.export_path);
            let mp4 = jpg.with_extension("mp4");
            pairs.push(lan::SendPair { src_name: row.media_filename.clone(), jpg, mp4 });
        }
    }
    Ok(pairs)
}

/// vivo 配对导出(D13):自带增量扫描 → 选段 → 落库
fn run_export(app: AppHandle) -> Result<ExportReport, String> {
    let s = Settings::load();
    if s.src_dir.is_empty() {
        return Err("请先在设置中选择源目录".into());
    }
    if s.export_dir.is_empty() {
        return Err("请先在设置中选择导出目录".into());
    }
    std::fs::create_dir_all(&s.export_dir).map_err(|e| format!("建导出目录失败:{e}"))?;
    let out_dir = Path::new(&s.export_dir);
    let db = Library::open()?;
    let (mut records, to_probe, dir_hash) = scan_plan(&db, &s.src_dir)?;
    records.extend(probe_new(&db, to_probe, &dir_hash, |_| {})?);
    if records.is_empty() {
        return Err("源目录里没有 MP4".into());
    }
    let params = quick_params();
    let mut rng = XorShift64::new(RNG_SEED);

    // D26:张数只依赖时长与模式(cliplet_count 与 pick 同口径)→ 零探测即可预知
    // 总数,进度条从第一刻起就有真实分母,不再等规划结束
    let total: usize = records
        .iter()
        .map(|r| quick_pick::cliplet_count(params.mode, params.window_w, r.duration))
        .sum();

    // 先把全部选段算完:预览卡数字与实跑严格一致(§14.1)
    // 跳黑/寻清晰开关打开时,给每个媒体挂真实像素探针(D19)
    let mut planned: Vec<(ScannedMedia, Vec<Cliplet>)> = Vec::new();
    let media_n = records.iter().filter(|r| r.duration > 0.0).count();
    let mut analyzed = 0usize;
    for r in &records {
        if r.duration <= 0.0 {
            continue;
        }
        let mut luma_probe =
            s.skip_black.then(|| FfLumaProbe { src: PathBuf::from(&r.path) });
        let mut sharp_probe =
            s.find_sharpest.then(|| FfSharpnessProbe::new(PathBuf::from(&r.path)));
        let mut probes = Probes {
            luma: luma_probe.as_mut().map(|p| p as &mut dyn LumaProbe),
            sharpness: sharp_probe.as_mut().map(|p| p as &mut dyn SharpnessProbe),
        };
        let out = pick(&MediaInfo::new(r.duration), &params, &mut rng, &mut probes);
        analyzed += 1;
        // D26:分析相事件 —— 规划阶段显示"分析中 i/N",不再卡 0% 沉默
        let _ = app.emit(
            "export-progress",
            Progress { done: analyzed, total: media_n, filename: r.filename.clone(), phase: "analyze".into() },
        );
        if let PickOutcome::Picked { cliplets, .. } = out {
            planned.push((r.clone(), cliplets));
        }
    }

    let mut report = ExportReport {
        output_dir: s.export_dir.clone(),
        ..Default::default()
    };
    let mut new_ids: Vec<i64> = Vec::new();
    let mut done = 0usize;
    for (m, cliplets) in planned {
        let src = Path::new(&m.path);
        let stem_base = src.file_stem().unwrap().to_string_lossy().into_owned();
        for (i, c) in cliplets.iter().enumerate() {
            let stem = format!("{stem_base}_{:03}_T{:07.3}", i + 1, c.center_t);
            let jpg_path = out_dir.join(format!("{stem}.jpg"));
            let step = (|| -> Result<(), String> {
                let id = livephoto_id(now_ms());
                // D26:封面与切窗是两个独立 ffmpeg 进程,并发跑
                let (cover, video) = std::thread::scope(|s| {
                    let a = s.spawn(|| extract_cover(src, c.center_t));
                    let b = s.spawn(|| cut_window(src, c.start_t, c.end_t - c.start_t, true));
                    (a.join(), b.join())
                });
                let cover = cover.map_err(|_| "封面线程崩溃")??;
                let video = video.map_err(|_| "切窗线程崩溃")??;
                let jpg = compose_vivo_cover(&cover, &id).map_err(|e| e.to_string())?;
                let mp4 = attach_vivo_uuid_box(&video, &id);
                std::fs::write(&jpg_path, &jpg)
                    .map_err(|e| format!("写 {stem}.jpg 失败:{e}"))?;
                std::fs::write(out_dir.join(format!("{stem}.mp4")), &mp4)
                    .map_err(|e| format!("写 {stem}.mp4 失败:{e}"))?;
                let row_id = db.record_export(m.id, 0, c.center_t, c.start_t, c.end_t, c.window_w, &jpg_path.to_string_lossy())?;
                new_ids.push(row_id);
                Ok(())
            })();
            match step {
                Ok(()) => report.ok += 1,
                Err(e) => report.failed.push(format!("{stem}:{e}")),
            }
            done += 1;
            let _ = app.emit(
                "export-progress",
                Progress { done, total, filename: stem, phase: "export".into() },
            );
        }
    }
    report.new_ids = new_ids;
    Ok(report)
}

#[tauri::command]
fn recent_exports(limit: i64) -> Result<Vec<tolive_core::db::ExportRow>, String> {
    let db = Library::open()?;
    db.recent_exports(limit)
}

// ---------- 局域网发送(D39)----------

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LanInfo {
    port: u16,
    token: String,
    ips: Vec<String>,
    payload: String,
    qr: String,
    connected: bool,
    device: String,
}

#[tauri::command]
fn lan_info(state: tauri::State<LanState>) -> LanInfo {
    let s = Settings::load();
    let ips = lan::lan_ips();
    let payload = lan::qr_payload(&s.lan_token, s.lan_port, &ips);
    let qr = lan::qr_svg(&payload).unwrap_or_default();
    let (connected, device) = state.hub.connected();
    LanInfo { port: s.lan_port, token: s.lan_token, ips, payload, qr, connected, device }
}

#[tauri::command]
async fn lan_send(state: tauri::State<'_, LanState>, ids: Vec<i64>) -> Result<lan::SendOutcome, String> {
    if ids.is_empty() {
        return Err("请先勾选要发送的成品".into());
    }
    if SEND_BUSY.swap(true, Ordering::SeqCst) {
        return Err("已有发送任务进行中".into());
    }
    let hub = state.hub.clone();
    let r = lan::send_pairs(&hub, pairs_for_ids(&ids)?).await;
    SEND_BUSY.store(false, Ordering::SeqCst);
    r
}

/// 重置配对码:旧手机的记忆失效,重连需要扫新码
#[tauri::command]
async fn lan_reset_token(state: tauri::State<'_, LanState>) -> Result<String, String> {
    let mut s = Settings::load();
    s.reset_token();
    state.hub.update_token(s.lan_token.clone()).await;
    Ok(s.lan_token.clone())
}

/// 精选 F 键:±radius 内寻拉普拉斯方差峰(与快速模式同一套取峰算法,D19)
#[tauri::command]
async fn find_sharpest(src: String, center: f64, radius: f64) -> Result<(f64, f64), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut probe = FfSharpnessProbe::new(PathBuf::from(&src));
        Ok(quick_pick::find_sharpest_peak(&mut probe, center, radius))
    })
    .await
    .map_err(|e| format!("{e}"))?
}

// ---------- 人工精选(M3,PRD §7) ----------

/// 有旗标的媒体(跨视频批量)
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FlaggedMedia {
    path: String,
    filename: String,
    duration: f64,
    flags: Vec<SidecarFlag>,
}

/// 视频元信息(时间轴初始化用)
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaProbe {
    duration: f64,
    fps: f64,
    width: i64,
    height: i64,
    lrf_path: Option<String>,
}

#[tauri::command]
fn load_flags(src: String) -> Vec<SidecarFlag> {
    sidecar::load(Path::new(&src))
        .map(|s| s.flags)
        .unwrap_or_default()
}

#[tauri::command]
fn save_flags(src: String, flags: Vec<SidecarFlag>) -> Result<(), String> {
    let srcp = Path::new(&src);
    let duration = probe_duration(srcp).unwrap_or(0.0);
    let sc = Sidecar {
        source: srcp.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        source_sha256: None,
        duration,
        window_default: Settings::load().window_w,
        flags,
        updated_at: now_secs(),
    };
    sidecar::save(srcp, &sc)
}

#[tauri::command]
async fn probe_media(src: String) -> Result<MediaProbe, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (duration, fps, width, height) =
            probe_video(Path::new(&src)).ok_or_else(|| "ffprobe 读取失败".to_string())?;
        Ok(MediaProbe {
            duration,
            fps,
            width,
            height,
            lrf_path: find_lrf(Path::new(&src)).map(|p| p.to_string_lossy().into_owned()),
        })
    })
    .await
    .map_err(|e| format!("{e}"))?
}

/// 跨视频旗标汇总(有 sidecar 且非空者)
#[tauri::command]
fn all_flags(dir: String) -> Result<Vec<FlaggedMedia>, String> {
    let mut out = Vec::new();
    for p in list_mp4s(&dir, Settings::load().recursive_scan)? {
        if let Some(sc) = sidecar::load(&p)
            && !sc.flags.is_empty()
        {
            out.push(FlaggedMedia {
                path: p.to_string_lossy().into_owned(),
                filename: p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                duration: sc.duration,
                flags: sc.flags,
            });
        }
    }
    Ok(out)
}

/// 单旗导出(vivo 配对,mode=1 精选落库);前端按旗循环调用
#[tauri::command]
async fn export_cliplet(
    src: String,
    center: f64,
    start: f64,
    end: f64,
    mode: i64,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = Settings::load();
        if s.export_dir.is_empty() {
            return Err("请先在设置中选择导出目录".into());
        }
        let out_dir = Path::new(&s.export_dir);
        std::fs::create_dir_all(out_dir).map_err(|e| format!("建导出目录失败:{e}"))?;
        let db = Library::open()?;
        let media_id = db
            .find_media(&src)?
            .map(|m| m.id)
            .ok_or_else(|| "源未入库,请先扫描".to_string())?;
        let srcp = Path::new(&src);
        let stem_base = srcp.file_stem().unwrap().to_string_lossy().into_owned();
        let stem = format!("{stem_base}_T{:07.3}", center);
        let id = livephoto_id(now_ms());
        let cover = extract_cover(srcp, center)?;
        let video = cut_window(srcp, start, end - start, true)?;
        let jpg = compose_vivo_cover(&cover, &id).map_err(|e| e.to_string())?;
        let mp4 = attach_vivo_uuid_box(&video, &id);
        let jpg_path = out_dir.join(format!("{stem}.jpg"));
        std::fs::write(&jpg_path, &jpg).map_err(|e| format!("写 {stem}.jpg 失败:{e}"))?;
        std::fs::write(out_dir.join(format!("{stem}.mp4")), &mp4)
            .map_err(|e| format!("写 {stem}.mp4 失败:{e}"))?;
        db.record_export(media_id, mode, center, start, end, s.window_w, &jpg_path.to_string_lossy())?;
        Ok(jpg_path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("导出线程失败:{e}"))?
}

#[tauri::command]
fn get_settings() -> Settings {
    Settings::load()
}

#[tauri::command]
fn save_settings(settings: Settings) -> Result<Settings, String> {
    let old_ffmpeg = Settings::load().ffmpeg_dir;
    settings.save()?;
    if old_ffmpeg != settings.ffmpeg_dir {
        // 工具链目录变更即时生效(D29):下一次 spawn 前重解析,无需重启
        tolive_mp::ffmpeg::relocate();
    }
    Ok(settings)
}

#[tauri::command]
fn reset_settings() -> Settings {
    let s = Settings::default();
    s.save().ok();
    tolive_mp::ffmpeg::relocate();
    s
}

/// 工具链体检(D29):启动时报告 ffmpeg/ffprobe 的解析路径、来源与版本
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ToolsInfo {
    ffmpeg: String,
    ffprobe: String,
    source: String,
    version: String,
}

#[tauri::command]
async fn check_tools() -> Result<ToolsInfo, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let t = tolive_mp::ffmpeg::tools();
        ToolsInfo {
            ffmpeg: t.ffmpeg.to_string_lossy().into_owned(),
            ffprobe: t.ffprobe.to_string_lossy().into_owned(),
            source: t.source.clone(),
            version: tolive_mp::ffmpeg::ffmpeg_version().unwrap_or_default(),
        }
    })
    .await
    .map_err(|e| format!("体检线程失败:{e}"))
}

#[tauri::command]
fn open_dir(dir: String) {
    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // 窗口尺寸/最大化随关随记、启动即恢复(D25);不记位置,防换屏跑丢
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        )
        .setup(|app| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
            }
            // D39 局域网发送服务:常驻监听。端口被占/防火墙拦截只记 stderr,主功能不受影响
            let s = Settings::load();
            let eh = app.handle().clone();
            let hub = LanHub::new(
                s.lan_token.clone(),
                Arc::new(move |ev: LanEvent| {
                    let _ = eh.emit("lan-event", ev);
                }),
            );
            app.manage(LanState { hub: hub.clone() });
            let port = s.lan_port;
            tauri::async_runtime::spawn(async move {
                if let Err(e) = hub.serve(port).await {
                    eprintln!("局域网发送服务未启动:{e}(端口被占用?可在设置里改 lan_port)");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            scan_dir,
            resolve_drop,
            gen_posters,
            gen_tl_strip,
            export_quick,
            recent_exports,
            lan_info,
            lan_send,
            lan_reset_token,
            get_settings,
            save_settings,
            reset_settings,
            check_tools,
            load_flags,
            save_flags,
            probe_media,
            all_flags,
            export_cliplet,
            find_sharpest,
            open_dir
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
