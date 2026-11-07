//! ToLive 桌面壳:M2.0 快速模式端到端(扫描 → 规则预览 → 导出 vivo 配对)。
//!
//! 精选模式(M3)、SQLite 库(M2.5)、缩略胶片条随后续里程碑落地;
//! 导出管线复用 tolive-core(选段)与 tolive-mp(ffmpeg + vivo 凭据)。

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use tolive_core::{pick, Cliplet, CountMode, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64};
use tolive_mp::ffmpeg::{cut_window, extract_cover, probe_duration};
use tolive_mp::{attach_vivo_uuid_box, compose_vivo_cover, livephoto_id};

const RNG_SEED: u64 = 0x546F_4C69_7665_0001; // 固定种子:M2.0 的导出可复现

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MediaSummary {
    path: String,
    filename: String,
    duration: f64,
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
    window_w: f64,
    jitter: f64,
    by_length: bool,
    max_n: u32,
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

/// 已扫描媒体(内存态;SQLite 持久化随 M2.5 落地)
struct Library(Mutex<Vec<MediaSummary>>);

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

fn quick_params(req: &QuickRequest) -> QuickParams {
    QuickParams {
        window_w: req.window_w,
        jitter: req.jitter,
        mode: if req.by_length {
            CountMode::ByLength { max_n: req.max_n }
        } else {
            CountMode::Fixed3
        },
        ..QuickParams::default()
    }
}

#[tauri::command]
fn scan_dir(dir: String, lib: State<Library>) -> Result<Vec<MediaSummary>, String> {
    let files = list_mp4s(&dir)?;
    if files.is_empty() {
        *lib.0.lock().unwrap() = vec![];
        return Ok(vec![]);
    }
    // ffprobe 元数据并行读取(8 线程;PRD §14.5:扫描不解码视频)
    let threads = 8.min(files.len());
    let chunk = files.len().div_ceil(threads);
    let mut all: Vec<MediaSummary> = std::thread::scope(|s| {
        files
            .chunks(chunk)
            .map(|c| {
                s.spawn(move || {
                    c.iter()
                        .filter_map(|p| {
                            probe_duration(p).map(|d| MediaSummary {
                                path: p.to_string_lossy().into_owned(),
                                filename: p.file_name().unwrap().to_string_lossy().into_owned(),
                                duration: d,
                            })
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    all.sort_by(|a, b| a.path.cmp(&b.path));
    *lib.0.lock().unwrap() = all.clone();
    Ok(all)
}

#[tauri::command]
fn plan_quick(req: QuickRequest) -> Result<RulePreview, String> {
    let files = list_mp4s(&req.src_dir)?;
    let params = quick_params(&req);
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
    lib: State<'_, Library>,
) -> Result<ExportReport, String> {
    let media = lib.0.lock().unwrap().clone();
    if media.is_empty() {
        return Err("请先扫描源目录".into());
    }
    tauri::async_runtime::spawn_blocking(move || run_export(app, req, media))
        .await
        .map_err(|e| format!("导出线程失败:{e}"))?
}

/// vivo 配对导出(D13):每窗产 <stem>.jpg + <stem>.mp4(H.264 Baseline)
fn run_export(
    app: AppHandle,
    req: QuickRequest,
    media: Vec<MediaSummary>,
) -> Result<ExportReport, String> {
    std::fs::create_dir_all(&req.export_dir).map_err(|e| format!("建导出目录失败:{e}"))?;
    let out_dir = Path::new(&req.export_dir);
    let params = quick_params(&req);
    let mut rng = XorShift64::new(RNG_SEED);

    // 先把全部选段算完:预览卡数字与实跑严格一致(§14.1)
    let mut planned: Vec<(MediaSummary, Vec<Cliplet>)> = Vec::new();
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
            let step = (|| -> Result<(), String> {
                let id = livephoto_id(now_ms());
                let cover = extract_cover(src, c.center_t)?;
                let video = cut_window(src, c.start_t, c.end_t - c.start_t, true)?;
                let jpg = compose_vivo_cover(&cover, &id).map_err(|e| e.to_string())?;
                let mp4 = attach_vivo_uuid_box(&video, &id);
                std::fs::write(out_dir.join(format!("{stem}.jpg")), &jpg)
                    .map_err(|e| format!("写 {stem}.jpg 失败:{e}"))?;
                std::fs::write(out_dir.join(format!("{stem}.mp4")), &mp4)
                    .map_err(|e| format!("写 {stem}.mp4 失败:{e}"))?;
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
        .manage(Library(Mutex::new(vec![])))
        .invoke_handler(tauri::generate_handler![scan_dir, plan_quick, export_quick, open_dir])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
