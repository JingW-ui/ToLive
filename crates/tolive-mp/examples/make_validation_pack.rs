//! 生成 vivo S15 真机验证包(开发工具,不属于发布产物)。
//!
//! 用法:cargo run -p tolive-mp --example make_validation_pack -- <源目录> <输出目录> [文件数=3]
//!
//! 流程:ffprobe 时长 → tolive-core::pick(固定 3 张、Δ=0 可复现)选窗 →
//! ffmpeg passthrough 切段(-c copy,-ss 为输入寻址,起点吸附关键帧,段长可能略大于窗宽)→
//! 抽中心帧作封面 → tolive-mp 合成 → §9.4 命名规则落盘 → 拆分自检 → manifest.txt。
//!
//! HEVC 源按 PRD §9.1「保持原画」直通(vivo 支持 HEVC 解码),不弹转码路径。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use tolive_core::{pick, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64};
use tolive_mp::{compose_motion_photo_jpg, split_motion_photo_jpg};

static TMP_N: AtomicUsize = AtomicUsize::new(0);

fn tmp_path(ext: &str) -> PathBuf {
    let n = TMP_N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("tolive_pack_{}_{n}.{ext}", std::process::id()))
}

fn run_ffmpeg(args: &[&str]) {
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

/// passthrough 切窗:-c copy,数据轨与 MJPEG 预览轨一律剥掉(§ dataset-survey)
fn cut_window(src: &Path, start: f64, width: f64) -> Vec<u8> {
    let tmp = tmp_path("mp4");
    run_ffmpeg(&[
        "-y",
        "-v",
        "error",
        "-ss",
        &format!("{start:.3}"),
        "-i",
        &src.to_string_lossy(),
        "-t",
        &format!("{width:.3}"),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-dn",
        "-c",
        "copy",
        "-movflags",
        "+faststart",
        &tmp.to_string_lossy(),
    ]);
    let data = std::fs::read(&tmp).expect("读切段");
    let _ = std::fs::remove_file(&tmp);
    data
}

/// 抽中心帧作封面(输入寻址解码到指定时刻,主轨 1080p,MJPEG 预览轨分辨率不够)
fn extract_cover(src: &Path, center: f64) -> Vec<u8> {
    let tmp = tmp_path("jpg");
    run_ffmpeg(&[
        "-y",
        "-v",
        "error",
        "-ss",
        &format!("{center:.3}"),
        "-i",
        &src.to_string_lossy(),
        "-map",
        "0:v:0",
        "-frames:v",
        "1",
        "-q:v",
        "2",
        &tmp.to_string_lossy(),
    ]);
    let data = std::fs::read(&tmp).expect("读封面");
    let _ = std::fs::remove_file(&tmp);
    data
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("用法: make_validation_pack <源目录> <输出目录> [文件数=3]");
        std::process::exit(2);
    }
    let src_dir = PathBuf::from(&args[1]);
    let out_dir = PathBuf::from(&args[2]);
    let max_files: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3);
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
    let mut manifest = String::from("file\tcover_bytes\tvideo_bytes\ttotal_bytes\n");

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
        let stem = src.file_stem().unwrap().to_string_lossy().to_string();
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
            let video = cut_window(src, c.start_t, c.end_t - c.start_t);
            let cover = extract_cover(src, c.center_t);
            let jpg = compose_motion_photo_jpg(&cover, &video).expect("合成失败");
            let (cover_back, video_back) = split_motion_photo_jpg(&jpg).expect("自检拆分失败");
            assert_eq!(video_back, video, "拆回视频段不一致:{stem}");
            let filename = format!("{stem}_{seq:03}_T{:07.3}.jpg", c.center_t);
            std::fs::write(out_dir.join(&filename), &jpg).expect("写产物失败");
            manifest.push_str(&format!(
                "{filename}\t{}\t{}\t{}\n",
                cover_back.len(),
                video.len(),
                jpg.len()
            ));
            made += 1;
            eprintln!(
                "✓ {filename}  cover {}B + video {}B",
                cover_back.len(),
                video.len()
            );
        }
    }
    std::fs::write(out_dir.join("manifest.txt"), manifest).expect("写 manifest 失败");
    eprintln!("共 {made} 张 → {}", out_dir.display());
    if made == 0 {
        std::process::exit(1);
    }
}
