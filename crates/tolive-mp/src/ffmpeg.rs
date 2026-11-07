//! FFmpeg/ffprobe 子进程封装。
//!
//! 依赖 PATH 中的 ffmpeg/ffprobe(M2.0);FFmpegLocator(设置页指定 → PATH → 发行版内置)
//! 随 M2.5 落地。所有函数不 panic,错误以 String 返回(UI 直接展示)。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// 构造子进程命令;GUI 程序派生时抑制控制台窗口(D18)
fn command(prog: &str) -> Command {
    let mut c = Command::new(prog);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

fn tmp_path(ext: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("tolive_{}_{n}.{ext}", std::process::id()))
}

fn run_ffmpeg(args: &[String]) -> Result<(), String> {
    let out = command("ffmpeg")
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
    let out = command("ffprobe")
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

/// 读视频元信息:(时长秒, 帧率 fps, 宽, 高)。帧率来自 r_frame_rate("24000/1001" 形式)。
pub fn probe_video(src: &Path) -> Option<(f64, f64, i64, i64)> {
    let out = command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,r_frame_rate,duration",
            "-of",
            "csv=p=0",
        ])
        .arg(src)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().next()?;
    let parts: Vec<&str> = line.split(',').collect();
    if parts.len() < 4 {
        return None;
    }
    let width = parts[0].trim().parse().ok()?;
    let height = parts[1].trim().parse().ok()?;
    let rate = parts[2].trim();
    let fps = match rate.split_once('/') {
        Some((a, b)) => {
            let na: f64 = a.trim().parse().ok()?;
            let nb: f64 = b.trim().parse().ok()?;
            if nb <= 0.0 {
                return None;
            }
            na / nb
        }
        None => rate.parse().ok()?,
    };
    let duration = parts[3].trim().parse().ok()?;
    Some((duration, fps, width, height))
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

/// 胶片条抽帧:fps 滤镜等间隔取 count 帧,单次 ffmpeg 进程、mjpeg 管道输出。
/// 调用方决定帧源(LRF 代理优先,无代理用正片——D14)。
pub fn extract_filmstrip(
    src: &Path,
    count: usize,
    out_dir: &Path,
    duration: f64,
) -> Result<Vec<PathBuf>, String> {
    if duration <= 0.0 || count == 0 {
        return Err("时长或张数非法".into());
    }
    let out = command("ffmpeg")
        .args([
            "-v",
            "error",
            "-i",
        ])
        .arg(src)
        .args(["-vf", &format!("fps={count}/{duration:.6}"), "-frames:v", &count.to_string(), "-f", "mjpeg", "pipe:1"])
        .output()
        .map_err(|e| format!("启动 ffmpeg 失败:{e}"))?;
    if !out.status.success() {
        let tail = String::from_utf8_lossy(&out.stderr);
        let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!("胶片条抽帧失败:{last}"));
    }
    let jpegs = split_jpegs(&out.stdout);
    if jpegs.is_empty() {
        return Err("胶片条抽帧无输出".into());
    }
    std::fs::create_dir_all(out_dir).map_err(|e| format!("建缩略目录失败:{e}"))?;
    let mut paths = Vec::with_capacity(jpegs.len());
    for (i, jpg) in jpegs.iter().enumerate() {
        let p = out_dir.join(format!("{i:03}.jpg"));
        std::fs::write(&p, jpg).map_err(|e| format!("写缩略失败:{e}"))?;
        paths.push(p);
    }
    Ok(paths)
}

/// 把 mjpeg 管道的连续 JPEG 流按 SOI/EOI 标记切分
fn split_jpegs(buf: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 1 < buf.len() {
        if buf[i] == 0xFF && buf[i + 1] == 0xD8 {
            let mut j = i + 2;
            let mut end = None;
            while j + 1 < buf.len() {
                if buf[j] == 0xFF && buf[j + 1] == 0xD9 {
                    end = Some(j + 1);
                    break;
                }
                j += 1;
            }
            if let Some(e) = end {
                out.push(buf[i..=e].to_vec());
                i = e + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::split_jpegs;

    #[test]
    fn splits_concatenated_jpegs() {
        // mjpeg 管道输出 = 背靠背的完整 JPEG(FFD8…FFD9),无夹杂物
        let a = [0xFFu8, 0xD8, 0x01, 0xFF, 0xD9];
        let b = [0xFFu8, 0xD8, 0x02, 0x03, 0x04, 0xFF, 0xD9];
        let mut buf = a.to_vec();
        buf.extend_from_slice(&b);
        let out = split_jpegs(&buf);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], a);
        assert_eq!(out[1], b);
    }
}
