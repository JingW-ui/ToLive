//! 生成真机验证包(开发工具,不属于发布产物)。
//!
//! 用法:cargo run -p tolive-mp --example make_validation_pack -- <源目录> <输出目录> [文件数=3] [mode]
//!   mode = vivo(默认) → Mimo 兼容配对(D13):<stem>.jpg + <stem>.mp4,双端同 ID 凭据,
//!                          MP4 走 H.264 Baseline 转码(Mimo 同款)+ faststart
//!          single        → GCamera 单文件 append(v1/v2 路线,vivo 实测不识别,留给小米/三星)
//!
//! vivo 模式输出两文件同名配对;single 模式输出单 .jpg。命名均遵循 PRD §9.4。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use tolive_core::{pick, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64};
use tolive_mp::ffmpeg::{cut_window, extract_cover, probe_duration};
use tolive_mp::{compose_motion_photo_jpg, vivo};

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
            let cover = extract_cover(src, c.center_t).expect("抽封面失败");
            let video = cut_window(src, c.start_t, c.end_t - c.start_t, vivo_mode).expect("切段失败");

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
                eprintln!(
                    "✓ {stem}.jpg/.mp4  cover {}B + video {}B  id={id}",
                    cover_jpg.len(),
                    video_mp4.len()
                );
            } else {
                let jpg = compose_motion_photo_jpg(&cover, &video).expect("合成失败");
                let filename = format!("{stem}.jpg");
                std::fs::write(out_dir.join(&filename), &jpg).expect("写产物失败");
                manifest.push_str(&format!(
                    "{filename}\t{}\t{}\t-\n",
                    jpg.len() - video.len(),
                    video.len()
                ));
                eprintln!(
                    "✓ {filename}  cover {}B + video {}B",
                    jpg.len() - video.len(),
                    video.len()
                );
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
