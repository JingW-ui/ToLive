//! ToLive 桌面壳。
//!
//! M2.5:SQLite 库(tolive-core::db)+ 增量扫描(path+size+mtime)+ LRF 代理缩略胶片条
//! + 导出落库与「导出记录」查询。快速模式端到端(M2.0)行为不变。

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use tolive_core::db::{fnv1a_hex, tolive_home, Library, MediaRecord};
use tolive_core::{pick, Cliplet, CountMode, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64};
use tolive_mp::ffmpeg::{cut_window, extract_cover, extract_filmstrip, probe_duration};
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
pub struct SampleRow {
    filename: String,
    duration: f64,
    centers: Vec<f64>,
}

/// §6.5 规则预览卡的数据
#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct RulePreview {
    media_total: usize,
    skipped: Vec<String>,
    degraded: Vec<String>,
    normal: usize,
    cliplet_total: usize,
    samples: Vec<SampleRow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickRequest {
    src_dir: String,
    export_dir: String,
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

/// 本会话已扫描的卡片(导出管线的数据源)
struct LibraryState(Mutex<Vec<MediaCard>>);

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

/// 已有缩略目录且文件数达标则复用;否则抽帧生成
fn ensure_thumbs(
    db: &Library,
    id: i64,
    src: &Path,
    lrf_path: &Option<String>,
    duration: f64,
    cached_dir: Option<String>,
) -> Result<(String, Vec<String>), String> {
    let want = filmstrip_count(duration);
    if let Some(td) = cached_dir {
        let files = list_thumb_files(Path::new(&td));
        if files.len() >= 4 {
            return Ok((td, files));
        }
    }
    let key = fnv1a_hex(&format!(
        "{}|{}|{}",
        src.to_string_lossy(),
        src.metadata().map(|m| m.len()).unwrap_or(0),
        mtime_secs(src)
    ));
    let root = tolive_home().join("thumbs").join(&key);
    let source: PathBuf = lrf_path.as_ref().map(PathBuf::from).unwrap_or_else(|| src.to_path_buf());
    let paths = extract_filmstrip(&source, want, &root, duration)
        .map_err(|e| format!("缩略条生成失败({}):{e}", src.file_name().unwrap_or_default().to_string_lossy()))?;
    let dir_str = root.to_string_lossy().into_owned();
    db.set_thumb_dir(id, &dir_str)?;
    let thumbs = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    Ok((dir_str, thumbs))
}

#[tauri::command]
fn scan_dir(app: AppHandle, dir: String, state: State<LibraryState>) -> Result<Vec<MediaCard>, String> {
    let files = list_mp4s(&dir)?;
    let total = files.len();
    if total == 0 {
        *state.0.lock().unwrap() = vec![];
        return Ok(vec![]);
    }
    let db = Library::open()?;
    let dir_hash = fnv1a_hex(&format!("dir|{dir}"));
    let mut cards: Vec<MediaCard> = Vec::with_capacity(total);
    for (done, p) in files.iter().enumerate() {
        let path_str = p.to_string_lossy().into_owned();
        let filename = p.file_name().unwrap().to_string_lossy().into_owned();
        let size = p.metadata().map(|m| m.len() as i64).unwrap_or(0);
        let mtime = mtime_secs(p);

        // 增量:path + size + mtime 命中即复用(不再 ffprobe,D14)
        let (id, duration, lrf_path, cached_thumbs) = match db.find_media(&path_str)? {
            Some(r)
                if r.size == size && r.mtime == mtime && r.duration > 0.0 =>
            {
                (r.id, r.duration, r.lrf_path, r.thumb_dir)
            }
            _ => {
                let d = probe_duration(p).unwrap_or(0.0);
                let lrf = find_lrf(p).map(|x| x.to_string_lossy().into_owned());
                let rec = MediaRecord {
                    path: path_str.clone(),
                    dir_hash: dir_hash.clone(),
                    size,
                    mtime,
                    filename: filename.clone(),
                    duration: d,
                    lrf_path: lrf.clone(),
                    scan_state: 2,
                    ..Default::default()
                };
                let id = db.upsert_media(&rec)?;
                (id, d, lrf, None)
            }
        };

        let (thumb_dir, thumbs) =
            ensure_thumbs(&db, id, p, &lrf_path, duration, cached_thumbs)?;
        let _ = thumb_dir;

        cards.push(MediaCard {
            id,
            path: path_str,
            filename,
            duration,
            lrf: lrf_path.is_some(),
            thumbs,
        });
        let _ = app.emit(
            "scan-progress",
            Progress {
                done: done + 1,
                total,
                filename: cards.last().unwrap().filename.clone(),
            },
        );
    }
    *state.0.lock().unwrap() = cards.clone();
    Ok(cards)
}

/// 参数唯一真值在 `~/.tolive/settings.json`(dev-decisions D15)
fn quick_params() -> QuickParams {
    let s = tolive_core::settings::Settings::load();
    QuickParams {
        window_w: s.window_w,
        jitter: s.jitter,
        mode: if s.by_length {
            CountMode::ByLength { max_n: s.max_n }
        } else {
            CountMode::Fixed3
        },
        ..QuickParams::default()
    }
}

#[tauri::command]
fn get_settings() -> tolive_core::settings::Settings {
    tolive_core::settings::Settings::load()
}

#[tauri::command]
fn save_settings(
    settings: tolive_core::settings::Settings,
) -> Result<tolive_core::settings::Settings, String> {
    settings.save()?;
    Ok(settings)
}

#[tauri::command]
fn reset_settings() -> tolive_core::settings::Settings {
    let s = tolive_core::settings::Settings::default();
    s.save().ok();
    s
}

#[tauri::command]
fn plan_quick(req: QuickRequest) -> Result<RulePreview, String> {
    let files = list_mp4s(&req.src_dir)?;
    let params = quick_params();
    let mut rng = XorShift64::new(RNG_SEED);
    let mut pv = RulePreview::default();
    for p in files {
        let Some(d) = probe_duration(&p) else { continue };
        pv.media_total += 1;
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        match pick(&MediaInfo::new(d), &params, &mut rng, &mut Probes::none()) {
            PickOutcome::SkippedTooShort => pv.skipped.push(name),
            PickOutcome::Picked { cliplets, degraded } => {
                pv.cliplet_total += cliplets.len();
                if degraded {
                    pv.degraded.push(name.clone());
                } else {
                    pv.normal += 1;
                }
                if pv.samples.len() < 3 {
                    pv.samples.push(SampleRow {
                        filename: name,
                        duration: d,
                        centers: cliplets.iter().map(|c| c.center_t).collect(),
                    });
                }
            }
        }
    }
    Ok(pv)
}

#[tauri::command]
async fn export_quick(
    app: AppHandle,
    req: QuickRequest,
    state: State<'_, LibraryState>,
) -> Result<ExportReport, String> {
    let media = state.0.lock().unwrap().clone();
    if media.is_empty() {
        return Err("请先扫描源目录".into());
    }
    tauri::async_runtime::spawn_blocking(move || run_export(app, req, media))
        .await
        .map_err(|e| format!("导出线程失败:{e}"))?
}

/// vivo 配对导出(D13)并落库(§10.1 cliplet,导出记录页数据源)
fn run_export(
    app: AppHandle,
    req: QuickRequest,
    media: Vec<MediaCard>,
) -> Result<ExportReport, String> {
    std::fs::create_dir_all(&req.export_dir).map_err(|e| format!("建导出目录失败:{e}"))?;
    let out_dir = Path::new(&req.export_dir);
    let db = Library::open()?;
    let params = quick_params();
    let mut rng = XorShift64::new(RNG_SEED);

    // 先把全部选段算完:预览卡数字与实跑严格一致(§14.1)
    let mut planned: Vec<(MediaCard, Vec<Cliplet>)> = Vec::new();
    let mut total = 0usize;
    for m in &media {
        let out = pick(&MediaInfo::new(m.duration), &params, &mut rng, &mut Probes::none());
        if let PickOutcome::Picked { cliplets, .. } = out {
            total += cliplets.len();
            planned.push((m.clone(), cliplets));
        }
    }

    let mut report = ExportReport {
        output_dir: req.export_dir.clone(),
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
                db.record_export(m.id, c.center_t, c.start_t, c.end_t, c.window_w, &jpg_path.to_string_lossy())?;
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(LibraryState(Mutex::new(vec![])))
        .invoke_handler(tauri::generate_handler![
            scan_dir,
            plan_quick,
            export_quick,
            recent_exports,
            get_settings,
            save_settings,
            reset_settings,
            open_dir
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
