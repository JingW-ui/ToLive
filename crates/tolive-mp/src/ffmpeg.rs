//! FFmpeg/ffprobe 子进程封装。
//!
//! 依赖 PATH 中的 ffmpeg/ffprobe(M2.0);FFmpegLocator(设置页指定 → PATH → 发行版内置)
//! 随 M2.5 落地。所有函数不 panic,错误以 String 返回(UI 直接展示)。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn tmp_path(ext: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("tolive_{}_{n}.{ext}", std::process::id()))
}

fn run_ffmpeg(args: &[String]) -> Result<(), String> {
    let out = Command::new("ffmpeg")
        .args(args)
        .output()
        .map_err(|e| format!("启动 ffmpeg 失败(需要 PATH 中有 ffmpeg):{e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let tail = String::from_utf8_lossy(&out.stderr);
    let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    Err(format!("ffmpeg 失败:{last}"))
}

/// 读视频流时长(秒);失败返回 None(调用方决定跳过或重试)
pub fn probe_duration(src: &Path) -> Option<f64> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(src)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.trim().split(',').next()?.trim().parse().ok()
}

/// 切窗。`transcode=false` passthrough(`-c copy`,起点吸附关键帧,段长可能略大于窗宽);
/// true 则 H.264 Baseline 重编码(Mimo 同款,时长精确)。数据轨/MJPEG 预览轨一律剥离。
pub fn cut_window(src: &Path, start: f64, width: f64, transcode: bool) -> Result<Vec<u8>, String> {
    let tmp = tmp_path("mp4");
    let mut args: Vec<String> = ["-y", "-v", "error", "-ss"].iter().map(|s| s.to_string()).collect();
    args.push(format!("{start:.3}"));
    args.push("-i".into());
    args.push(src.to_string_lossy().into_owned());
    args.push("-t".into());
    args.push(format!("{width:.3}"));
    args.extend(["-map", "0:v:0", "-map", "0:a:0", "-dn"].iter().map(|s| s.to_string()));
    if transcode {
        args.extend(
            [
                "-c:v", "libx264", "-profile:v", "baseline", "-pix_fmt", "yuv420p", "-preset",
                "fast", "-crf", "20", "-c:a", "copy",
            ]
            .iter()
            .map(|s| s.to_string()),
        );
    } else {
        args.extend(["-c", "copy"].iter().map(|s| s.to_string()));
    }
    args.extend(["-movflags", "+faststart"].iter().map(|s| s.to_string()));
    args.push(tmp.to_string_lossy().into_owned());
    run_ffmpeg(&args)?;
    let data = std::fs::read(&tmp).map_err(|e| format!("读切段失败:{e}"))?;
    let _ = std::fs::remove_file(&tmp);
    Ok(data)
}

/// 抽指定时刻的单帧作封面 JPEG(主轨;MJPEG 预览轨分辨率不够)。
pub fn extract_cover(src: &Path, center: f64) -> Result<Vec<u8>, String> {
    let tmp = tmp_path("jpg");
    let mut args: Vec<String> = ["-y", "-v", "error", "-ss"].iter().map(|s| s.to_string()).collect();
    args.push(format!("{center:.3}"));
    args.push("-i".into());
    args.push(src.to_string_lossy().into_owned());
    args.extend(["-map", "0:v:0", "-frames:v", "1", "-q:v", "2"].iter().map(|s| s.to_string()));
    args.push(tmp.to_string_lossy().into_owned());
    run_ffmpeg(&args)?;
    let data = std::fs::read(&tmp).map_err(|e| format!("读封面失败:{e}"))?;
    let _ = std::fs::remove_file(&tmp);
    Ok(data)
}
