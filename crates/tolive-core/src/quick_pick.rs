//! 快速模式选段算法(PRD §6)。
//!
//! 纯逻辑、零 IO:亮度/清晰度探测经 [`crate::probes`] 注入,随机源用固定算法的
//! [`crate::rng::XorShift64`];Δ=0 时算法不触随机,跨平台逐位可复现(PRD §14.1)。
//!
//! 张数与锚点以 §14.1 验收值为准;与 §6.2/§6.3 字面矛盾之处的裁定见
//! `docs/dev-decisions.md` D1/D5/D6/D7/D8/D9。

use crate::probes::{LumaProbe, SharpnessProbe};
use crate::rng::XorShift64;
use crate::types::{flag, Cliplet, CoverFrom, CountMode, MediaInfo, PickOutcome, QuickParams};
use crate::Probes;

/// 短于该时长(秒)整条跳过(PRD §6.2)
pub const MIN_DURATION: f64 = 3.0;
/// 开头黑帧判定:平均亮度阈值(8bit 归一)
pub const BLACK_LUMA_THRESHOLD: f64 = 0.08;
/// 开头黑帧判定的扫描跨度(秒)
pub const BLACK_SCAN_SPAN: f64 = 2.0;
/// 跳黑右移 center 的封顶比例:不超过 T×0.45(PRD §6.4)
pub const BLACK_CENTER_CAP_RATIO: f64 = 0.45;
/// 首个正常亮度点的扫描步长(秒)
pub const LUMA_SCAN_STEP: f64 = 0.1;
/// 亮度探针单次采样的跨度(秒)
pub const LUMA_SAMPLE_SPAN: f64 = 0.2;
/// 寻最清晰帧的搜索半径(秒);精选模式可放宽到 ±1.5(PRD §6.4,M3 落地)
pub const SHARP_SEARCH_RADIUS: f64 = 0.5;
/// 寻最清晰帧的等距采样数
pub const SHARP_SAMPLE_COUNT: usize = 7;
/// 峰值拉普拉斯方差低于该值视为静止画面,放弃微调(0-255 像素尺度;M6 校准)
pub const SHARP_MIN_VARIANCE: f64 = 60.0;
/// 亮度批量采样的步数/批:D26 每批一个 FFmpeg 进程,批间保留早退
pub const LUMA_BATCH_STEPS: usize = 30;

const EPS: f64 = 1e-9;

/// 张数 = f(时长, 模式):与 [`pick`] 内部计数逐字一致,但零探测即可算出,
/// 供导出预知进度总数(D26)。短于 [`MIN_DURATION`] 返回 0(与 SkippedTooShort 对齐)。
pub fn cliplet_count(mode: CountMode, window_w: f64, duration: f64) -> usize {
    let t = duration;
    if t < MIN_DURATION {
        return 0;
    }
    match mode {
        // 固定 3 张:装不下 3 窗(T < 3W)直接退化 1 张,不阶梯(dev-decisions D1)
        CountMode::Fixed3 => {
            if t < 3.0 * window_w {
                1
            } else {
                3
            }
        }
        // 按长度递增:T ≤ 10s 恒 1 张;否则 ceil(T/12) 封顶(dev-decisions D5)
        CountMode::ByLength { max_n } => {
            if t <= 10.0 {
                1
            } else {
                ((t / 12.0).ceil() as u32).clamp(1, max_n) as usize
            }
        }
    }
}

/// 对单个媒体执行快速选段,返回 [`PickOutcome`]。
///
/// `probes` 中为 `None` 的探针会使对应「轻智能」静默跳过(即使参数开着),
/// 因此 UI 可以先跑通主流程、再逐步接入 FFmpeg 抽帧实现。
pub fn pick(
    media: &MediaInfo,
    params: &QuickParams,
    rng: &mut XorShift64,
    probes: &mut Probes<'_>,
) -> PickOutcome {
    let t = media.duration;
    if t < MIN_DURATION {
        return PickOutcome::SkippedTooShort;
    }

    // T < W 时整条收缩为窗(dev-decisions D7)
    let window_w = if t < params.window_w {
        t
    } else {
        params.window_w
    };
    let safe_lo = window_w / 2.0;
    let safe_hi = t - window_w / 2.0;

    // 张数只依赖时长与模式(D26 抽出为 cliplet_count,导出端零探测复用同一口径)
    let n = cliplet_count(params.mode, params.window_w, t);

    // 锚点:N=1 取中点;否则在 20% ~ 80% 区间均匀铺(§6.2 公式,dev-decisions D5)
    let anchors: Vec<f64> = if n == 1 {
        vec![t / 2.0]
    } else {
        let (lo, hi) = (t * 0.20, t * 0.80);
        (0..n)
            .map(|i| lo + (hi - lo) * i as f64 / (n - 1) as f64)
            .collect()
    };

    // 跳黑帧:开头 2s 均值低于阈值才触发,一次性预算首个正常亮度点(dev-decisions D8)
    let mut head_dark = false;
    let mut first_normal: Option<f64> = None;
    if params.skip_black
        && let Some(l) = probes.luma.as_mut()
    {
        let l: &mut dyn LumaProbe = &mut **l;
        head_dark = l.mean_luma(0.0, BLACK_SCAN_SPAN.min(t)) < BLACK_LUMA_THRESHOLD;
        if head_dark {
            first_normal = find_first_normal(l, t);
        }
    }

    let mut cliplets = Vec::with_capacity(n);
    for &a in &anchors {
        let j = if params.jitter > 0.0 {
            rng.range(-params.jitter, params.jitter)
        } else {
            0.0
        };
        // 安全区间 clamp 与 ±Δ 界取交集,交集为空退回安全区间(dev-decisions D6)
        let lo = safe_lo.max(a - params.jitter);
        let hi = safe_hi.min(a + params.jitter);
        let mut center = if lo <= hi {
            (a + j).clamp(lo, hi)
        } else {
            a.clamp(safe_lo, safe_hi)
        };

        if head_dark
            && let Some(fnp) = first_normal
            && center < fnp
        {
            center = fnp
                .min(t * BLACK_CENTER_CAP_RATIO)
                .clamp(safe_lo, safe_hi);
        }

        let mut cover_from = CoverFrom::Center;
        let mut flags = 0u8;
        if params.find_sharpest
            && let Some(s) = probes.sharpness.as_mut()
        {
            let (c, moved) =
                sharpest_center(&mut **s, center, SHARP_SEARCH_RADIUS, safe_lo, safe_hi);
            if moved {
                center = c;
                cover_from = CoverFrom::Sharpest;
                flags |= flag::SHARPENED;
            }
        }

        let start = center - window_w / 2.0;
        cliplets.push(Cliplet {
            center_t: center,
            start_t: start,
            end_t: start + window_w,
            window_w,
            cover_from,
            flags,
        });
    }

    let degraded = matches!(params.mode, CountMode::Fixed3) && n == 1;
    PickOutcome::Picked { cliplets, degraded }
}

/// 在 [0, T×0.45] 内以固定步长找首个亮度正常点;找不到返回 None(不瞎推,D8)。
/// D26:按批交给探针(FFmpeg 实现每批一个进程),批间保留"找到即停"的早退。
fn find_first_normal(probe: &mut dyn LumaProbe, total: f64) -> Option<f64> {
    let cap = total * BLACK_CENTER_CAP_RATIO;
    let mut t = 0.0;
    while t <= cap + EPS {
        let remaining_steps = ((cap + EPS - t) / LUMA_SCAN_STEP).floor() as usize + 1;
        let n = LUMA_BATCH_STEPS.min(remaining_steps);
        let ts: Vec<f64> = (0..n).map(|i| t + i as f64 * LUMA_SCAN_STEP).collect();
        let samples: Vec<(f64, f64)> =
            ts.iter().map(|ti| (*ti, LUMA_SAMPLE_SPAN)).collect();
        for (ti, v) in ts.into_iter().zip(probe.mean_lumas(&samples)) {
            if v >= BLACK_LUMA_THRESHOLD {
                return Some(ti);
            }
        }
        t += n as f64 * LUMA_SCAN_STEP;
    }
    None
}

/// 采样:以 center 为中点、±radius 等距取 SHARP_SAMPLE_COUNT 帧,
/// 返回 (最佳偏移, 峰值方差, center 帧方差)。
/// D26:采样点一次性交给探针(FFmpeg 实现合并为一个进程)。
fn sample_peak(
    probe: &mut dyn SharpnessProbe,
    center: f64,
    radius: f64,
) -> (f64, f64, f64) {
    let mid = SHARP_SAMPLE_COUNT / 2;
    let ts: Vec<f64> = (0..SHARP_SAMPLE_COUNT)
        .map(|i| center - radius + 2.0 * radius * i as f64 / (SHARP_SAMPLE_COUNT - 1) as f64)
        .collect();
    let vars = probe.laplacian_variances(&ts);
    let mut best_off = 0.0;
    let mut best_var = f64::NEG_INFINITY;
    for (i, v) in vars.iter().enumerate() {
        if *v > best_var {
            best_var = *v;
            best_off = ts[i] - center;
        }
    }
    let center_var = vars.get(mid).copied().unwrap_or(f64::NEG_INFINITY);
    (best_off, best_var, center_var)
}

/// 以 center 为中点、±radius 等距采样,取拉普拉斯方差峰。
/// 移动需同时满足:峰值达静止阈值、严格优于 center 帧、峰不在 center 本身(D9)。
pub fn sharpest_center(
    probe: &mut dyn SharpnessProbe,
    center: f64,
    radius: f64,
    safe_lo: f64,
    safe_hi: f64,
) -> (f64, bool) {
    let (best_off, best_var, center_var) = sample_peak(probe, center, radius);
    if best_var < SHARP_MIN_VARIANCE || best_var <= center_var || best_off.abs() <= EPS {
        return (center, false);
    }
    let target = (center + best_off)
        .clamp(center - radius, center + radius)
        .clamp(safe_lo, safe_hi);
    (target, true)
}

/// 精选模式 F 键(D16):±radius 内方差峰,含静止/不劣化保护。
/// 返回 (新中心, 峰值方差);不挪时新中心 = 原中心。
pub fn find_sharpest_peak(
    probe: &mut dyn SharpnessProbe,
    center: f64,
    radius: f64,
) -> (f64, f64) {
    let (best_off, best_var, center_var) = sample_peak(probe, center, radius);
    if best_var < SHARP_MIN_VARIANCE || best_var <= center_var {
        return (center, best_var.max(center_var));
    }
    let target = (center + best_off).clamp(center - radius, center + radius);
    (target, best_var)
}
