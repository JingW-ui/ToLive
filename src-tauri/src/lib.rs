//! ToLive 桌面壳。
//!
//! M2.6:源目录/导出目录/导出参数全部持久化于 `~/.tolive/settings.json`,
//! 源目录跨模式共用(快速 = 人工精选)。快速模式 = 选目录 → 一键导出:
//! 导出命令自带增量扫描(不依赖先点扫描,缩略条仅素材库展示用)。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use tolive_core::db::{fnv1a_hex, tolive_home, Library, MediaRecord};
use tolive_core::probes::{LumaProbe, SharpnessProbe};
use tolive_core::settings::Settings;
use tolive_core::sidecar::{self, Sidecar, SidecarFlag};
use tolive_core::{
    pick, quick_pick, Cliplet, CountMode, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64,
};
use tolive_mp::ffmpeg::{
    cut_window, extract_cover, extract_filmstrip, probe_duration, probe_video, FfLumaProbe,
    FfSharpnessProbe,
};
use tolive_mp::{attach_vivo_uuid_box, compose_vivo_cover, livephoto_id};

const RNG_SEED: u64 = 0x546F_4C69_7665_0001; // 固定种子:同参数导出可复现

/// 库视图卡片(胶片条已就绪)
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaCard {
    id: i64,
    path: String,
    filename: String,
    duration: f64,
    lrf: bool,
    thumbs: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    done: usize,
    total: usize,
    filename: String,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    ok: usize,
    failed: Vec<String>,
    output_dir: String,
}

/// 增量扫描的产物(不含缩略,导出/计划用)
#[derive(Clone)]
struct ScannedMedia {
    id: i64,
    path: String,
    filename: String,
    duration: f64,
}

fn list_mp4s(dir: &str) -> Result<Vec<PathBuf>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("读目录失败:{e}"))?;
    let mut v: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .map(|e| e.eq_ignore_ascii_case("mp4"))
                .unwrap_or(false)
        })
        .collect();
    v.sort();
    Ok(v)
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

/// §5.1:N = clamp(ceil(T/8), 4, 16)
fn filmstrip_count(duration: f64) -> usize {
    ((duration / 8.0).ceil() as usize).clamp(4, 16)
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

/// 增量扫描:path + size + mtime 命中即复用(不再 ffprobe,D14)。
/// 新文件的 ffprobe 并行执行(8 线程,仅元数据);缩略条不在此生成。
fn scan_records(db: &Library, dir: &str) -> Result<Vec<ScannedMedia>, String> {
    let files = list_mp4s(dir)?;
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
    // 并行 ffprobe(仅元数据,不解码)
    let probed: Vec<(PathBuf, String, f64, Option<String>)> = std::thread::scope(|s| {
        let chunk = to_probe.len().div_ceil(8).max(1);
        to_probe
            .chunks(chunk)
            .map(|c| {
                s.spawn(move || {
                    c.iter()
                        .map(|p| {
                            let duration = probe_duration(p).unwrap_or(0.0);
                            let lrf = find_lrf(p).map(|x| x.to_string_lossy().into_owned());
                            (
                                p.clone(),
                                p.file_name().unwrap().to_string_lossy().into_owned(),
                                duration,
                                lrf,
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut out = reused;
    for (p, filename, duration, lrf) in probed {
        let size = p.metadata().map(|m| m.len() as i64).unwrap_or(0);
        let mtime = mtime_secs(&p);
        let rec = MediaRecord {
            path: p.to_string_lossy().into_owned(),
            dir_hash: dir_hash.clone(),
            size,
            mtime,
            filename: filename.clone(),
            duration,
            lrf_path: lrf,
            scan_state: 2,
            ..Default::default()
        };
        let id = db.upsert_media(&rec)?;
        out.push(ScannedMedia {
            id,
            path: p.to_string_lossy().into_owned(),
            filename,
            duration,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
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
struct ThumbJob {
    id: i64,
    path: String,
    filename: String,
    source: PathBuf,
    count: usize,
    root: PathBuf,
    duration: f64,
}

/// worker 产出的缩略结果:(media_id, 源路径, 缓存目录, 缩略文件)
type ThumbResult = (i64, String, PathBuf, Vec<String>);

/// 素材库扫描:纯增量扫描(path+size+mtime,新文件 8 线程并行 ffprobe)。
/// **不生成缩略条**——快速模式不等预览(D18);缩略条由 generate_thumbs 后台补齐。
#[tauri::command]
async fn scan_dir(app: AppHandle, dir: String) -> Result<Vec<MediaCard>, String> {
    if dir.is_empty() {
        return Err("请先选择源目录".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let db = Library::open()?;
        let records = scan_records(&db, &dir)?;
        let total = records.len();
        if total == 0 {
            return Ok(vec![]);
        }
        let mut cards: Vec<MediaCard> = Vec::with_capacity(total);
        for (idx, r) in records.iter().enumerate() {
            let thumbs = db
                .find_media(&r.path)?
                .and_then(|m| m.thumb_dir)
                .map(|td| list_thumb_files(Path::new(&td)))
                .unwrap_or_default();
            let _ = app.emit(
                "scan-progress",
                Progress { done: idx + 1, total, filename: r.filename.clone() },
            );
            cards.push(MediaCard {
                id: r.id,
                path: r.path.clone(),
                filename: r.filename.clone(),
                duration: r.duration,
                lrf: find_lrf(Path::new(&r.path)).is_some(),
                thumbs,
            });
        }
        Ok(cards)
    })
    .await
    .map_err(|e| format!("扫描线程失败:{e}"))?
}

/// thumb-ready 事件载荷:某素材的胶片条就绪
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ThumbReady {
    path: String,
    thumbs: Vec<String>,
}

/// 后台补齐缩略条:4 路 ffmpeg 并发,逐文件发 thumb-ready 事件;不阻塞任何流程(D18)。
#[tauri::command]
async fn generate_thumbs(app: AppHandle, dir: String) -> Result<usize, String> {
    if dir.is_empty() {
        return Ok(0);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let db = Library::open()?;
        let records = scan_records(&db, &dir)?;
        let jobs: Vec<ThumbJob> = records
            .iter()
            .filter_map(|r| {
                let cached = db.find_media(&r.path).ok().flatten().and_then(|m| m.thumb_dir);
                if let Some(td) = &cached
                    && list_thumb_files(Path::new(td)).len() >= 4
                {
                    return None;
                }
                let lrf = find_lrf(Path::new(&r.path));
                let source = lrf.clone().unwrap_or_else(|| PathBuf::from(&r.path));
                let key = fnv1a_hex(&format!(
                    "{}|{}|{}",
                    r.path,
                    Path::new(&r.path).metadata().map(|m| m.len()).unwrap_or(0),
                    mtime_secs(Path::new(&r.path))
                ));
                Some(ThumbJob {
                    id: r.id,
                    path: r.path.clone(),
                    filename: r.filename.clone(),
                    source,
                    count: filmstrip_count(r.duration),
                    root: tolive_home().join("thumbs").join(key),
                    duration: r.duration,
                })
            })
            .collect();
        let total = jobs.len();
        if total == 0 {
            return Ok(0);
        }
        let done = AtomicUsize::new(0);
        let ok = AtomicUsize::new(0);
        let results: Mutex<Vec<ThumbResult>> = Mutex::new(Vec::new());
        let warnings: Mutex<Vec<String>> = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            let chunk = jobs.len().div_ceil(4).max(1);
            let done_ref = &done;
            let ok_ref = &ok;
            let app_ref = &app;
            let results_ref = &results;
            let warnings_ref = &warnings;
            jobs.chunks(chunk).for_each(|job_chunk| {
                s.spawn(move || {
                    for j in job_chunk {
                        let res = extract_filmstrip(&j.source, j.count, &j.root, j.duration, false);
                        let d = done_ref.fetch_add(1, Ordering::Relaxed) + 1;
                        let _ = app_ref.emit(
                            "scan-progress",
                            Progress { done: d, total, filename: j.filename.clone() },
                        );
                        match res {
                            Ok(paths) => {
                                ok_ref.fetch_add(1, Ordering::Relaxed);
                                results_ref.lock().unwrap().push((
                                    j.id,
                                    j.path.clone(),
                                    j.root.clone(),
                                    paths
                                        .iter()
                                        .map(|p| p.to_string_lossy().into_owned())
                                        .collect(),
                                ));
                            }
                            Err(e) => warnings_ref
                                .lock()
                                .unwrap()
                                .push(format!("缩略条生成失败({}):{e}", j.filename)),
                        }
                    }
                });
            });
        });
        // worker 不碰 SQLite(Connection 非 Sync);落库与事件由协调线程完成
        for (id, path, root, thumbs) in results.into_inner().unwrap_or_default() {
            db.set_thumb_dir(id, &root.to_string_lossy())?;
            let _ = app.emit("thumb-ready", ThumbReady { path, thumbs });
        }
        for w in warnings.into_inner().unwrap_or_default() {
            let _ = app.emit("scan-warning", w);
        }
        Ok(ok.load(Ordering::Relaxed))
    })
    .await
    .map_err(|e| format!("缩略线程失败:{e}"))?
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
    tauri::async_runtime::spawn_blocking(move || run_export(app))
        .await
        .map_err(|e| format!("导出线程失败:{e}"))?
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
    let records = scan_records(&db, &s.src_dir)?;
    if records.is_empty() {
        return Err("源目录里没有 MP4".into());
    }
    let params = quick_params();
    let mut rng = XorShift64::new(RNG_SEED);

    // 先把全部选段算完:预览卡数字与实跑严格一致(§14.1)
    // 跳黑/寻清晰开关打开时,给每个媒体挂真实像素探针(D19)
    let mut planned: Vec<(ScannedMedia, Vec<Cliplet>)> = Vec::new();
    let mut total = 0usize;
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
        if let PickOutcome::Picked { cliplets, .. } = out {
            total += cliplets.len();
            planned.push((r.clone(), cliplets));
        }
    }

    let mut report = ExportReport {
        output_dir: s.export_dir.clone(),
        ..Default::default()
    };
    let mut done = 0usize;
    for (m, cliplets) in planned {
        let src = Path::new(&m.path);
        let stem_base = src.file_stem().unwrap().to_string_lossy().into_owned();
        for (i, c) in cliplets.iter().enumerate() {
            let stem = format!("{stem_base}_{:03}_T{:07.3}", i + 1, c.center_t);
            let jpg_path = out_dir.join(format!("{stem}.jpg"));
            let step = (|| -> Result<(), String> {
                let id = livephoto_id(now_ms());
                let cover = extract_cover(src, c.center_t)?;
                let video = cut_window(src, c.start_t, c.end_t - c.start_t, true)?;
                let jpg = compose_vivo_cover(&cover, &id).map_err(|e| e.to_string())?;
                let mp4 = attach_vivo_uuid_box(&video, &id);
                std::fs::write(&jpg_path, &jpg)
                    .map_err(|e| format!("写 {stem}.jpg 失败:{e}"))?;
                std::fs::write(out_dir.join(format!("{stem}.mp4")), &mp4)
                    .map_err(|e| format!("写 {stem}.mp4 失败:{e}"))?;
                db.record_export(m.id, 0, c.center_t, c.start_t, c.end_t, c.window_w, &jpg_path.to_string_lossy())?;
                Ok(())
            })();
            match step {
                Ok(()) => report.ok += 1,
                Err(e) => report.failed.push(format!("{stem}:{e}")),
            }
            done += 1;
            let _ = app.emit("export-progress", Progress { done, total, filename: stem });
        }
    }
    Ok(report)
}

#[tauri::command]
fn recent_exports(limit: i64) -> Result<Vec<tolive_core::db::ExportRow>, String> {
    let db = Library::open()?;
    db.recent_exports(limit)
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
    for p in list_mp4s(&dir)? {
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
    settings.save()?;
    Ok(settings)
}

#[tauri::command]
fn reset_settings() -> Settings {
    let s = Settings::default();
    s.save().ok();
    s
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            scan_dir,
            generate_thumbs,
            gen_tl_strip,
            export_quick,
            recent_exports,
            get_settings,
            save_settings,
            reset_settings,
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
