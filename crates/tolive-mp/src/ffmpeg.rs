//! FFmpeg/ffprobe 子进程封装。
//!
//! 工具链定位 FFmpegLocator(D29,M2.0 欠账):设置页指定 → TOLIVE_FFMPEG_DIR →
//! PATH → 程序目录,ffmpeg/ffprobe 同目录成对优先。所有函数不 panic,错误以
//! String 返回(UI 直接展示)。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use tolive_core::probes::{LumaProbe, SharpnessProbe};
use tolive_core::settings::Settings;

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// 已解析工具链:绝对路径与来源(供启动体检日志)
#[derive(Debug, Clone)]
pub struct ToolPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    /// 解析来源:设置指定 / 环境变量 / PATH / 程序目录 / 未找到(裸名兜底)
    pub source: String,
}

static TOOLS: OnceLock<Mutex<Option<Arc<ToolPaths>>>> = OnceLock::new();

/// 解析工具链(进程内缓存一次;relocate 后下次调用重解析)
pub fn tools() -> Arc<ToolPaths> {
    let cell = TOOLS.get_or_init(|| Mutex::new(None));
    cell.lock()
        .unwrap()
        .get_or_insert_with(|| Arc::new(resolve()))
        .clone()
}

/// 清空缓存:设置页改了 ffmpeg 目录后由 save_settings 调用,无需重启
pub fn relocate() {
    if let Some(cell) = TOOLS.get() {
        *cell.lock().unwrap() = None;
    }
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

/// 候选目录按优先级:设置指定 → 环境变量 → PATH 逐目录 → 程序目录(含 ffmpeg/ 子目录)
fn candidate_dirs() -> Vec<(PathBuf, &'static str)> {
    let mut dirs: Vec<(PathBuf, &'static str)> = Vec::new();
    let set = Settings::load().ffmpeg_dir;
    let set = set.trim();
    if !set.is_empty() {
        dirs.push((PathBuf::from(set), "设置指定"));
    }
    if let Ok(env_dir) = std::env::var("TOLIVE_FFMPEG_DIR") {
        let env_dir = env_dir.trim();
        if !env_dir.is_empty() {
            dirs.push((PathBuf::from(env_dir), "环境变量"));
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&paths) {
            dirs.push((p, "PATH"));
        }
    }
    // 发行版内置:exe 同目录及 ffmpeg/ 子目录
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push((dir.to_path_buf(), "程序目录"));
        dirs.push((dir.join("ffmpeg"), "程序目录"));
    }
    dirs
}

fn resolve() -> ToolPaths {
    resolve_from(&candidate_dirs())
}

/// 纯函数化的解析:成对命中优先,否则两侧独立回退,全无则裸名兜底(与 M2.0 同行为)
fn resolve_from(dirs: &[(PathBuf, &'static str)]) -> ToolPaths {
    let pair = dirs.iter().find_map(|(d, src)| {
        let f = d.join(exe_name("ffmpeg"));
        let p = d.join(exe_name("ffprobe"));
        (f.is_file() && p.is_file()).then_some((f, p, *src))
    });
    if let Some((f, p, src)) = pair {
        return ToolPaths { ffmpeg: f, ffprobe: p, source: src.to_string() };
    }
    let find = |name: &str| {
        dirs.iter().find_map(|(d, src)| {
            let full = d.join(exe_name(name));
            full.is_file().then_some((full, *src))
        })
    };
    let f = find("ffmpeg");
    ToolPaths {
        ffmpeg: f
            .as_ref()
            .map(|(full, _)| full.clone())
            .unwrap_or_else(|| PathBuf::from("ffmpeg")),
        ffprobe: find("ffprobe")
            .map(|(full, _)| full)
            .unwrap_or_else(|| PathBuf::from("ffprobe")),
        source: f
            .map(|(_, src)| src.to_string())
            .unwrap_or_else(|| "未找到(裸名兜底)".to_string()),
    }
}

/// `ffmpeg -version` 的版本段(如 "7.0.2-essentials_build");不可用返回 None
pub fn ffmpeg_version() -> Option<String> {
    let out = command("ffmpeg").arg("-version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    stdout.lines().next()?.split_whitespace().nth(2).map(str::to_string)
}

/// 构造子进程命令;GUI 程序派生时抑制控制台窗口(D18)
fn command(prog: &str) -> Command {
    let t = tools();
    let path = if prog == "ffprobe" { t.ffprobe.as_path() } else { t.ffmpeg.as_path() };
    let mut c = Command::new(path);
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
        .map_err(|e| {
            let t = tools();
            format!(
                "启动 ffmpeg 失败(路径:{},来源:{};可在设置页指定 ffmpeg 目录):{e}",
                t.ffmpeg.display(),
                t.source
            )
        })?;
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

/// 单帧封面(D27,Concat media-poster 同款):一次 seek 抽 1 帧、缩到 480 宽,
/// 直接落盘 `<out_dir>/poster.jpg`。约卡片显示宽的 2 倍,高分屏不糊、文件几十 KB。
/// 取帧时刻由调用方决定(min(0.25T, 2s));缓存命中判定在调用方。
pub fn extract_poster(src: &Path, out_dir: &Path, at: f64) -> Result<PathBuf, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("建封面目录失败:{e}"))?;
    let out = out_dir.join("poster.jpg");
    let tmp = tmp_path("jpg");
    let mut args: Vec<String> = ["-y", "-v", "error", "-ss"].iter().map(|s| s.to_string()).collect();
    args.push(format!("{at:.3}"));
    args.push("-i".into());
    args.push(src.to_string_lossy().into_owned());
    args.extend(
        ["-map", "0:v:0", "-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "3"]
            .iter()
            .map(|s| s.to_string()),
    );
    args.push(tmp.to_string_lossy().into_owned());
    run_ffmpeg(&args)?;
    std::fs::rename(&tmp, &out).or_else(|_| {
        // rename 跨卷失败时退回复制
        std::fs::copy(&tmp, &out)
            .map(|_| ())
            .map_err(|e| format!("写封面失败:{e}"))
    })?;
    let _ = std::fs::remove_file(&tmp);
    Ok(out)
}

/// 胶片条抽帧:fps 滤镜等间隔取 count 帧,单次 ffmpeg 进程、mjpeg 管道输出。
/// skipkey=true 只解码关键帧(-skip_frame nokey,长视频快一个数量级;帧时刻误差 ≤GOP≈1s),
/// 供精选页高密度时间轴条用;库卡片胶片条保持全帧精确。帧源由调用方决定(LRF 优先,D14)。
pub fn extract_filmstrip(
    src: &Path,
    count: usize,
    out_dir: &Path,
    duration: f64,
    skipkey: bool,
) -> Result<Vec<PathBuf>, String> {
    if duration <= 0.0 || count == 0 {
        return Err("时长或张数非法".into());
    }
    let mut cmd = command("ffmpeg");
    if skipkey {
        cmd.arg("-skip_frame").arg("nokey");
    }
    let out = cmd
        .args(["-v", "error", "-i"])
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


// ---------- 像素探针(M4:跳黑帧 / 寻最清晰帧的 FFmpeg 实现) ----------

/// 亮度探针抽帧尺寸(64×36 已足够判黑,D19)
const LUMA_W: u32 = 64;
const LUMA_H: u32 = 36;

/// 清晰度批量抽帧的网格加密倍率(D26):抽帧流密度 = 采样间隔 × 8,
/// 对齐取帧时误差 ≤ 1/16 采样间隔,与旧逐帧精确寻址基本落在同一源帧
const SHARP_SUBTICKS: f64 = 8.0;

/// 一次进程抽出 [t0, t0+dur] 的定频缩小灰度帧流(D26 批量探针的取数通道)。
/// fps 滤镜输出第 k 帧的时刻 ≈ t0 + k/fps(误差 ≤ 源帧间隔)。
fn raw_gray_strip(
    src: &Path,
    t0: f64,
    dur: f64,
    fps: f64,
    w: u32,
    h: u32,
) -> Result<Vec<u8>, String> {
    let out = command("ffmpeg")
        .args(["-v", "error", "-ss", &format!("{t0:.3}"), "-t", &format!("{dur:.3}"), "-i"])
        .arg(src)
        .args([
            "-vf",
            &format!("fps={fps},scale={w}:{h},format=gray"),
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("启动 ffmpeg 失败(需要 PATH 中有 ffmpeg):{e}"))?;
    if !out.status.success() {
        let tail = String::from_utf8_lossy(&out.stderr);
        let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!("灰度抽帧失败:{last}"));
    }
    Ok(out.stdout)
}

/// 抽单帧缩小的原始灰度图(像素级探针的取数通道)
fn raw_gray_frame(src: &Path, t: f64, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let out = command("ffmpeg")
        .args(["-v", "error", "-ss", &format!("{t:.3}"), "-i"])
        .arg(src)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={w}:{h},format=gray"),
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("启动 ffmpeg 失败(需要 PATH 中有 ffmpeg):{e}"))?;
    if !out.status.success() {
        let tail = String::from_utf8_lossy(&out.stderr);
        let last = tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(format!("灰度抽帧失败:{last}"));
    }
    Ok(out.stdout)
}

/// 4-邻域离散拉普拉斯的方差(0-255 像素尺度;跳过一圈边界)
fn laplacian_variance(px: &[u8], w: usize, h: usize) -> f64 {
    if w < 3 || h < 3 || px.len() < w * h {
        return 0.0;
    }
    let (mut sum, mut sum2, mut n) = (0.0f64, 0.0f64, 0usize);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let v = (f64::from(px[i - 1])
                + f64::from(px[i + 1])
                + f64::from(px[i - w])
                + f64::from(px[i + w]))
                - 4.0 * f64::from(px[i]);
            sum += v;
            sum2 += v * v;
            n += 1;
        }
    }
    if n == 0 {
        return 0.0;
    }
    let mean = sum / n as f64;
    sum2 / n as f64 - mean * mean
}

/// 寻最清晰帧探针:按时刻抽 160×90 灰度帧算拉普拉斯方差
pub struct FfSharpnessProbe {
    pub src: PathBuf,
    pub w: u32,
    pub h: u32,
}

impl FfSharpnessProbe {
    pub fn new(src: PathBuf) -> Self {
        Self {
            src,
            w: 160,
            h: 90,
        }
    }
}

impl SharpnessProbe for FfSharpnessProbe {
    fn laplacian_variance(&mut self, t: f64) -> f64 {
        match raw_gray_frame(&self.src, t, self.w, self.h) {
            Ok(px) if px.len() == (self.w as usize) * (self.h as usize) => {
                laplacian_variance(&px, self.w as usize, self.h as usize)
            }
            _ => 0.0,
        }
    }

    /// D26:等距采样点合并为一次 ffmpeg 进程 —— 整段抽帧流,内存里按时刻对齐取帧。
    /// 网格加密 SUBTICKS 倍,把对齐误差压到 ±1/(2·8·采样间隔)(120fps 源 ≈ ±2 帧);
    /// 网格帧缺失(EOF 截断)时退回单帧精确采样,数值与旧逐帧路径对齐。
    fn laplacian_variances(&mut self, ts: &[f64]) -> Vec<f64> {
        if ts.is_empty() {
            return Vec::new();
        }
        let t_min = ts.iter().cloned().fold(f64::INFINITY, f64::min);
        let t_max = ts.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let span = t_max - t_min;
        if span < 1e-6 {
            return ts.iter().map(|t| self.laplacian_variance(*t)).collect();
        }
        let fps = (ts.len() - 1) as f64 / span * SHARP_SUBTICKS;
        let fsz = (self.w as usize) * (self.h as usize);
        // 尾部留 0.2s 余量,保证网格末帧落地(fps 滤镜需要源帧盖到末刻)
        let buf = raw_gray_strip(&self.src, t_min, span + 0.2, fps, self.w, self.h)
            .unwrap_or_default();
        let frames: Vec<&[u8]> = buf.chunks_exact(fsz).collect();
        let mut out = Vec::with_capacity(ts.len());
        for t in ts {
            let k = (((t - t_min) * fps).round() as isize).max(0) as usize;
            let v = match frames.get(k) {
                Some(px) if px.len() == fsz => {
                    laplacian_variance(px, self.w as usize, self.h as usize)
                }
                _ => self.laplacian_variance(*t),
            };
            out.push(v);
        }
        out
    }
}

/// 跳黑帧亮度探针:抽 [t, t+span] 的 4fps 缩小灰度帧序列,取全像素平均亮度
pub struct FfLumaProbe {
    pub src: PathBuf,
}

impl LumaProbe for FfLumaProbe {
    fn mean_luma(&mut self, t: f64, span: f64) -> f64 {
        let span = span.max(0.05);
        let Ok(out) = command("ffmpeg")
            .args([
                "-v",
                "error",
                "-ss",
                &format!("{t:.3}"),
                "-t",
                &format!("{span:.3}"),
                "-i",
            ])
            .arg(&self.src)
            .args([
                "-vf",
                &format!("fps=4,scale={LUMA_W}:{LUMA_H},format=gray"),
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()
        else {
            return 1.0; // 读不到帧时视为正常亮度,不触发跳黑
        };
        if !out.status.success() || out.stdout.is_empty() {
            return 1.0; // 读不到帧时视为正常亮度,不触发跳黑
        }
        let sum: u64 = out.stdout.iter().map(|b| u64::from(*b)).sum();
        sum as f64 / out.stdout.len() as f64 / 255.0
    }

    /// D26:一批 (t, span) 亮度采样合并为一次 ffmpeg 进程 —— 抽覆盖全批的 4fps
    /// 缩小灰度流,窗口均值在内存里算。窗口 [t, t+max(span, 1/FPS)) 内无帧时
    /// 与单次语义一致视为正常亮度(1.0)。
    fn mean_lumas(&mut self, samples: &[(f64, f64)]) -> Vec<f64> {
        if samples.is_empty() {
            return Vec::new();
        }
        const FPS: f64 = 4.0;
        let t_min = samples
            .iter()
            .map(|s| s.0)
            .fold(f64::INFINITY, f64::min);
        let t_end = samples
            .iter()
            .map(|s| s.0 + s.1)
            .fold(f64::NEG_INFINITY, f64::max);
        let fsz = (LUMA_W as usize) * (LUMA_H as usize);
        let buf = raw_gray_strip(&self.src, t_min, (t_end - t_min).max(0.05), FPS, LUMA_W, LUMA_H)
            .unwrap_or_default();
        let frames: Vec<&[u8]> = buf.chunks_exact(fsz).collect();
        let mut out = Vec::with_capacity(samples.len());
        for (t, span) in samples {
            let w1 = t + span.max(1.0 / FPS);
            let k_lo = (((t - t_min) * FPS).ceil().max(0.0)) as usize;
            let k_hi = (((w1 - t_min) * FPS).ceil() as usize).min(frames.len());
            let wins = frames.get(k_lo..k_hi).unwrap_or(&[]);
            if wins.is_empty() {
                // 网格被 EOF 截断 → 退回单次采样,语义与逐帧路径一致
                out.push(self.mean_luma(*t, *span));
                continue;
            }
            let sum: u64 = wins
                .iter()
                .map(|f| f.iter().map(|b| u64::from(*b)).sum::<u64>())
                .sum();
            out.push(sum as f64 / (wins.len() * fsz) as f64 / 255.0);
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::{exe_name, resolve_from, split_jpegs};
    use std::path::{Path, PathBuf};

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

    fn fixture(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tolive_loc_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(dir: &Path, base: &str) {
        std::fs::write(dir.join(exe_name(base)), b"").unwrap();
    }

    #[test]
    fn pair_beats_earlier_partial() {
        // 高优先目录只有 ffmpeg,低优先目录成对 → 取成对(两侧版本一致性优先)
        let a = fixture("pair_hi");
        let b = fixture("pair_lo");
        touch(&a, "ffmpeg");
        touch(&b, "ffmpeg");
        touch(&b, "ffprobe");
        let t = resolve_from(&[(a, "设置指定"), (b.clone(), "PATH")]);
        assert_eq!(t.ffmpeg, b.join(exe_name("ffmpeg")));
        assert_eq!(t.ffprobe, b.join(exe_name("ffprobe")));
        assert_eq!(t.source, "PATH");
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn partial_falls_forward_per_binary() {
        // 任何目录都不成对:ffmpeg 取高优先目录,ffprobe 独立向后找
        let a = fixture("mix_hi");
        let b = fixture("mix_lo");
        touch(&a, "ffmpeg");
        touch(&b, "ffprobe");
        let t = resolve_from(&[(a.clone(), "设置指定"), (b.clone(), "PATH")]);
        assert_eq!(t.ffmpeg, a.join(exe_name("ffmpeg")));
        assert_eq!(t.ffprobe, b.join(exe_name("ffprobe")));
        assert_eq!(t.source, "设置指定");
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn nothing_found_bare_names() {
        // 全部候选落空 → 裸名兜底(与 M2.0 行为一致,由 spawn 错误提示指引)
        let t = resolve_from(&[]);
        assert_eq!(t.ffmpeg, Path::new("ffmpeg"));
        assert_eq!(t.ffprobe, Path::new("ffprobe"));
        assert!(t.source.contains("未找到"));
    }
}
