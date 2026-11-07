//! 生成 vivo S15 真机验证包(开发工具,不属于发布产物)。
//!
//! 用法:cargo run -p tolive-mp --example make_validation_pack -- <源目录> <输出目录> [文件数=3] [mode]
//!   mode = vivo(默认) → Mimo 兼容配对(D13):<stem>.jpg + <stem>.mp4,双端同 ID 凭据,
//!                          MP4 走 H.264 Baseline 转码(Mimo 同款)+ faststart
//!          single        → GCamera 单文件 append(v1/v2 路线,vivo 实测不识别,留给小米/三星)
//!
//! vivo 模式输出两文件同名配对;single 模式输出单 .jpg。命名均遵循 PRD §9.4。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tolive_core::{pick, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64};
use tolive_mp::{compose_motion_photo_jpg, vivo};

static TMP_N: AtomicUsize = AtomicUsize::new(0);

fn tmp_path(ext: &str) -> PathBuf {
    let n = TMP_N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("tolive_pack_{}_{n}.{ext}", std::process::id()))
}

fn run_ffmpeg(args: &[String]) {
    let status = Command::new("ffmpeg")
        .args(args)
        .status()
        .expect("启动 ffmpeg 失败(PATH 中需要 ffmpeg/ffprobe)");
    assert!(status.success(), "ffmpeg 失败:{args:?}");
}

fn probe_duration(src: &Path) -> Option<f64> {
    let out = Command::new("ffprobe")
        .args([
            "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=duration",
            "-of", "csv=p=0",
        ])
        .arg(src)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.trim().split(',').next()?.trim().parse().ok()
}

/// 切窗。transcode=false:passthrough(起点吸附关键帧);true:H.264 Baseline 重编码(Mimo 同款,时长精确)。
fn cut_window(src: &Path, start: f64, width: f64, transcode: bool) -> Vec<u8> {
    let tmp = tmp_path("mp4");
    let mut args: Vec<String> = [
        "-y", "-v", "error", "-ss", &format!("{start:.3}"), "-i",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    args.push(src.to_string_lossy().into_owned());
    args.extend(["-t".into(), format!("{width:.3}"), "-map".into(), "0:v:0".into(), "-map".into(), "0:a:0".into(), "-dn".into()]);
    if transcode {
        args.extend([
            "-c:v".into(), "libx264".into(), "-profile:v".into(), "baseline".into(),
            "-pix_fmt".into(), "yuv420p".into(), "-preset".into(), "fast".into(),
            "-crf".into(), "20".into(), "-c:a".into(), "copy".into(),
        ]);
    } else {
        args.extend(["-c".into(), "copy".into()]);
    }
    args.extend(["-movflags".into(), "+faststart".into(), tmp.to_string_lossy().into_owned()]);
    run_ffmpeg(&args);
    let data = std::fs::read(&tmp).expect("读切段");
    let _ = std::fs::remove_file(&tmp);
    data
}

/// 抽中心帧作封面(输入寻址解码到指定时刻,主轨 1080p)
fn extract_cover(src: &Path, center: f64) -> Vec<u8> {
    let tmp = tmp_path("jpg");
    run_ffmpeg(&[
        "-y".into(), "-v".into(), "error".into(), "-ss".into(), format!("{center:.3}"), "-i".into(),
        src.to_string_lossy().into_owned(), "-map".into(), "0:v:0".into(), "-frames:v".into(),
        "1".into(), "-q:v".into(), "2".into(), tmp.to_string_lossy().into_owned(),
    ]);
    let data = std::fs::read(&tmp).expect("读封面");
    let _ = std::fs::remove_file(&tmp);
    data
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("用法: make_validation_pack <源目录> <输出目录> [文件数=3] [vivo|single]");
        std::process::exit(2);
    }
    let src_dir = PathBuf::from(&args[1]);
    let out_dir = PathBuf::from(&args[2]);
    let max_files: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3);
    let mode = args.get(4).map(|s| s.as_str()).unwrap_or("vivo");
    let vivo_mode = match mode {
        "vivo" => true,
        "single" => false,
        other => {
            eprintln!("未知 mode:{other}(可选 vivo|single)");
            std::process::exit(2);
        }
    };
    std::fs::create_dir_all(&out_dir).expect("创建输出目录失败");

    let mut mp4s: Vec<PathBuf> = std::fs::read_dir(&src_dir)
        .expect("读源目录失败")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .map(|e| e.eq_ignore_ascii_case("mp4"))
                .unwrap_or(false)
        })
        .collect();
    mp4s.sort();

    let mut rng = XorShift64::new(1);
    let mut used_files = 0usize;
    let mut made = 0usize;
    let mut manifest = String::from("stem\tcover_bytes\tvideo_bytes\tlivephoto_id\n");

    for src in &mp4s {
        if used_files >= max_files {
            break;
        }
        let Some(duration) = probe_duration(src) else {
            eprintln!("⚠ ffprobe 失败,跳过: {}", src.display());
            continue;
        };
        if duration < 9.0 {
            eprintln!("· 跳过(<9s 会退化): {} ({duration:.1}s)", src.display());
            continue;
        }
        used_files += 1;
        let stem_base = src.file_stem().unwrap().to_string_lossy().to_string();
        let outcome = pick(
            &MediaInfo::new(duration),
            &QuickParams {
                jitter: 0.0, // Δ=0:验证包内容确定、可复现
                ..QuickParams::default()
            },
            &mut rng,
            &mut Probes::none(),
        );
        let PickOutcome::Picked { cliplets, .. } = outcome else {
            continue;
        };
        for (i, c) in cliplets.iter().enumerate() {
            let seq = i + 1;
            let stem = format!("{stem_base}_{seq:03}_T{:07.3}", c.center_t);
            let cover = extract_cover(src, c.center_t);
            let video = cut_window(src, c.start_t, c.end_t - c.start_t, vivo_mode);

            if vivo_mode {
                // D13:同名配对 + 双端同 ID 凭据;MP4 H.264 Baseline + faststart
                let id = vivo::livephoto_id(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap()
                        .as_millis(),
                );
                let cover_jpg = vivo::compose_vivo_cover(&cover, &id).expect("vivo 封面合成失败");
                let video_mp4 = vivo::attach_vivo_uuid_box(&video, &id);
                std::fs::write(out_dir.join(format!("{stem}.jpg")), &cover_jpg).expect("写封面失败");
                std::fs::write(out_dir.join(format!("{stem}.mp4")), &video_mp4).expect("写视频失败");
                manifest.push_str(&format!(
                    "{stem}\t{}\t{}\t{id}\n",
                    cover_jpg.len(),
                    video_mp4.len()
                ));
                eprintln!("✓ {stem}.jpg/.mp4  cover {}B + video {}B  id={id}", cover_jpg.len(), video_mp4.len());
            } else {
                let jpg = compose_motion_photo_jpg(&cover, &video).expect("合成失败");
                let filename = format!("{stem}.jpg");
                std::fs::write(out_dir.join(&filename), &jpg).expect("写产物失败");
                manifest.push_str(&format!("{filename}\t{}\t{}\t-\n", jpg.len() - video.len(), video.len()));
                eprintln!("✓ {filename}  cover {}B + video {}B", jpg.len() - video.len(), video.len());
            }
            made += 1;
        }
    }
    std::fs::write(out_dir.join("manifest.txt"), manifest).expect("写 manifest 失败");
    eprintln!("共 {made} 张(mode={mode})→ {}", out_dir.display());
    if made == 0 {
        std::process::exit(1);
    }
}
