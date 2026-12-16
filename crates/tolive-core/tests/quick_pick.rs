//! 快速选段算法边界单测 —— 对应 PRD §14.1 的库级可验子集。
//!
//! 真机/端到端项(扫描不解码、产物 ffprobe 一致性等)在 M2 的 E2E 中覆盖。

use tolive_core::flag;
use tolive_core::probes::{LumaProbe, SharpnessProbe};
use tolive_core::{
    pick, CoverFrom, CountMode, MediaInfo, PickOutcome, Probes, QuickParams, XorShift64,
};

// ---------- 夹具 ----------

fn media(t: f64) -> MediaInfo {
    MediaInfo::new(t)
}

fn fixed3(window_w: f64, jitter: f64) -> QuickParams {
    QuickParams {
        window_w,
        jitter,
        ..QuickParams::default()
    }
}

fn bylength(window_w: f64, jitter: f64, max_n: u32) -> QuickParams {
    QuickParams {
        window_w,
        jitter,
        mode: CountMode::ByLength { max_n },
        ..QuickParams::default()
    }
}

/// 前段黑帧、之后恒定亮度的假亮度探针
struct BlackHeadLuma {
    black_end: f64,
    normal: f64,
}

impl LumaProbe for BlackHeadLuma {
    fn mean_luma(&mut self, t: f64, span: f64) -> f64 {
        let hi = t + span;
        let black = (self.black_end.min(hi) - t).max(0.0);
        let norm = (span - black).max(0.0);
        norm * self.normal / span
    }
}

/// 在 peak_t 附近(±0.05s)有方差峰的假清晰度探针
struct FakeSharp {
    peak_t: f64,
    peak_var: f64,
    base_var: f64,
}

impl SharpnessProbe for FakeSharp {
    fn laplacian_variance(&mut self, t: f64) -> f64 {
        if (t - self.peak_t).abs() < 0.05 {
            self.peak_var
        } else {
            self.base_var
        }
    }
}

struct PanicLuma;
impl LumaProbe for PanicLuma {
    fn mean_luma(&mut self, _: f64, _: f64) -> f64 {
        panic!("luma probe should not be called")
    }
}

struct PanicSharp;
impl SharpnessProbe for PanicSharp {
    fn laplacian_variance(&mut self, _: f64) -> f64 {
        panic!("sharpness probe should not be called")
    }
}

fn picked(out: &PickOutcome) -> (&Vec<tolive_core::Cliplet>, bool) {
    match out {
        PickOutcome::Picked { cliplets, degraded } => (cliplets, *degraded),
        PickOutcome::SkippedTooShort => panic!("expected Picked, got SkippedTooShort"),
    }
}

fn centers(cs: &[tolive_core::Cliplet]) -> Vec<f64> {
    cs.iter().map(|c| c.center_t).collect()
}

// ---------- 跳过与边界(§14.1) ----------

#[test]
fn too_short_is_skipped() {
    let out = pick(&media(2.9), &fixed3(3.0, 0.6), &mut XorShift64::new(1), &mut Probes::none());
    assert_eq!(out, PickOutcome::SkippedTooShort);
}

#[test]
fn boundary_3s_yields_one() {
    // T=3.0, W=3.0 → 窗 [0,3] 恰好装下 1 张(§14.1 边界值)
    let out = pick(&media(3.0), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut Probes::none());
    let (cs, _) = picked(&out);
    assert_eq!(cs.len(), 1);
    assert!((cs[0].start_t - 0.0).abs() < 1e-9 && (cs[0].end_t - 3.0).abs() < 1e-9);
}

#[test]
fn window_shrinks_when_shorter_than_window() {
    // D7:T=3.5 < W=4.0 → 整条收缩为窗
    let out = pick(&media(3.5), &fixed3(4.0, 0.0), &mut XorShift64::new(1), &mut Probes::none());
    let (cs, degraded) = picked(&out);
    assert_eq!(cs.len(), 1);
    assert!(degraded);
    assert!((cs[0].window_w - 3.5).abs() < 1e-9);
    assert!(cs[0].start_t >= -1e-9 && cs[0].end_t <= 3.5 + 1e-9);
}

#[test]
fn edge_t_equals_w_plus_eps_does_not_panic() {
    // §14.1:T = W + 0.1 不抛错、窗不越界
    let out = pick(&media(3.1), &fixed3(3.0, 1.5), &mut XorShift64::new(7), &mut Probes::none());
    let (cs, _) = picked(&out);
    assert_eq!(cs.len(), 1);
    assert!(cs[0].start_t >= -1e-9 && cs[0].end_t <= 3.1 + 1e-9);
}

// ---------- 张数策略(§14.1) ----------

#[test]
fn fixed3_does_not_grow_with_length() {
    for t in [9.0, 60.0, 300.0] {
        let out = pick(&media(t), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut Probes::none());
        let (cs, degraded) = picked(&out);
        assert_eq!(cs.len(), 3, "T={t}");
        assert!(!degraded, "T={t}");
    }
}

#[test]
fn fixed3_degrades_to_one_below_3w() {
    // D1:装不下 3 窗直接退化 1 张(不阶梯到 2)
    for t in [5.0, 8.9] {
        let out = pick(&media(t), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut Probes::none());
        let (cs, degraded) = picked(&out);
        assert_eq!(cs.len(), 1, "T={t}");
        assert!(degraded, "T={t}");
    }
}

#[test]
fn bylength_counts_match_acceptance() {
    // §14.1:15→2、30→3、60→5、300→8(D5:ceil(T/12))
    for (t, expect) in [
        (10.0, 1usize),
        (11.0, 1),
        (12.0, 1),
        (15.0, 2),
        (24.0, 2),
        (30.0, 3),
        (36.0, 3),
        (60.0, 5),
        (300.0, 8),
    ] {
        let out = pick(&media(t), &bylength(3.0, 0.0, 8), &mut XorShift64::new(1), &mut Probes::none());
        let (cs, degraded) = picked(&out);
        assert_eq!(cs.len(), expect, "T={t}");
        assert!(!degraded, "bylength never reports degraded, T={t}");
    }
}

#[test]
fn bylength_cap_is_configurable() {
    let out = pick(&media(300.0), &bylength(3.0, 0.0, 12), &mut XorShift64::new(1), &mut Probes::none());
    assert_eq!(picked(&out).0.len(), 12, "封顶改 12 后 300s → 12");

    let out = pick(&media(300.0), &bylength(3.0, 0.0, 3), &mut XorShift64::new(1), &mut Probes::none());
    assert_eq!(picked(&out).0.len(), 3, "封顶改 3 后长视频也只出 3");
}

// ---------- 锚点公式(D5:以 §6.2 为基准) ----------

#[test]
fn anchors_follow_uniform_20_80_formula() {
    let out = pick(&media(300.0), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut Probes::none());
    for (c, expect) in centers(picked(&out).0).iter().zip([60.0, 150.0, 240.0]) {
        assert!((c - expect).abs() < 1e-9, "center {c} != {expect}");
    }

    let out = pick(&media(9.0), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut Probes::none());
    for (c, expect) in centers(picked(&out).0).iter().zip([1.8, 4.5, 7.2]) {
        assert!((c - expect).abs() < 1e-9, "center {c} != {expect}");
    }

    // 单张取中点
    let out = pick(&media(5.0), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut Probes::none());
    assert!((picked(&out).0[0].center_t - 2.5).abs() < 1e-9);
}

// ---------- 抖动(§14.1) ----------

#[test]
fn jitter_keeps_center_within_anchor_plus_delta_and_bounds() {
    // T=9 是最紧的合法样本:锚点 7.2 + Δ=0.6 会顶到窗界(D6 交集 clamp 的回归)
    let params = fixed3(3.0, 0.6);
    let anchors = [1.8f64, 4.5, 7.2];
    let mut rng = XorShift64::new(42);
    let mut first: Option<Vec<f64>> = None;
    let mut all_same = true;
    for run in 0..500 {
        let out = pick(&media(9.0), &params, &mut rng, &mut Probes::none());
        let (cs, _) = picked(&out);
        assert_eq!(cs.len(), 3);
        let cs_centers = centers(cs);
        for (i, c) in cs_centers.iter().enumerate() {
            let a = anchors[i];
            assert!(
                *c >= a - 0.6 - 1e-9 && *c <= a + 0.6 + 1e-9,
                "run {run}: center {c} outside ±Δ of anchor {a}"
            );
            assert!(
                *c >= 1.5 - 1e-9 && *c <= 7.5 + 1e-9,
                "run {run}: center {c} outside safe region"
            );
            let clip = &cs[i];
            assert!(
                clip.start_t >= -1e-9 && clip.end_t <= 9.0 + 1e-9,
                "run {run}: window out of bounds: {clip:?}"
            );
        }
        match &first {
            None => first = Some(cs_centers),
            Some(f) => {
                if f != &cs_centers {
                    all_same = false;
                }
            }
        }
    }
    assert!(!all_same, "500 次抖动全相同,方差为 0");
}

#[test]
fn delta_zero_is_deterministic_across_seeds() {
    // §14.1:Δ=0 完全确定、可复现(种子不影响结果)
    let params = fixed3(3.0, 0.0);
    let a = pick(&media(47.0), &params, &mut XorShift64::new(999), &mut Probes::none());
    let b = pick(&media(47.0), &params, &mut XorShift64::new(0xdead_beef), &mut Probes::none());
    assert_eq!(a, b);
}

// ---------- 跳黑帧(§14.1 / D8) ----------

#[test]
fn black_head_pushes_center_right_within_cap() {
    // T=20:黑到 5.0s,之后亮度 0.3;锚点1=4.0 应右移到首个正常点,且 ≤ T×0.45=9
    let mut p = BlackHeadLuma { black_end: 5.0, normal: 0.3 };
    let mut probes = Probes { luma: Some(&mut p), sharpness: None };
    let out = pick(&media(20.0), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut probes);
    let cs = picked(&out).0;
    assert!((cs[0].center_t - 4.9).abs() < 1e-6, "center1 = {}", cs[0].center_t);
    assert!(cs[0].center_t <= 20.0 * 0.45 + 1e-9);
    // 锚点2=10、锚点3=16 已在正常区,不动
    assert!((cs[1].center_t - 10.0).abs() < 1e-9);
    assert!((cs[2].center_t - 16.0).abs() < 1e-9);
}

#[test]
fn black_head_no_normal_point_within_cap_keeps_center() {
    // T=9:黑到 5.5s,cap=4.05 内无正常点 → 不动(不瞎推)
    let mut p = BlackHeadLuma { black_end: 5.5, normal: 0.3 };
    let mut probes = Probes { luma: Some(&mut p), sharpness: None };
    let out = pick(&media(9.0), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut probes);
    let cs = picked(&out).0;
    assert!((cs[0].center_t - 1.8).abs() < 1e-9);
}

#[test]
fn skip_black_off_does_not_probe() {
    let mut p = PanicLuma;
    let mut probes = Probes { luma: Some(&mut p), sharpness: None };
    let params = QuickParams { skip_black: false, ..fixed3(3.0, 0.0) };
    let out = pick(&media(9.0), &params, &mut XorShift64::new(1), &mut probes);
    assert_eq!(picked(&out).0.len(), 3); // 不 panic 即通过
}

// ---------- 寻最清晰帧(§14.1 / D9) ----------

#[test]
fn sharpest_moves_center_to_variance_peak() {
    // 「中心糊、±0.4s 锐」样本:center 6.0 处 var 10,5.5 处 var 200 → center 移到 5.5
    let mut p = FakeSharp { peak_t: 5.5, peak_var: 200.0, base_var: 10.0 };
    let mut probes = Probes { luma: None, sharpness: Some(&mut p) };
    let out = pick(&media(12.0), &bylength(3.0, 0.0, 1), &mut XorShift64::new(1), &mut probes);
    let (cs, _) = picked(&out);
    assert_eq!(cs.len(), 1);
    assert!((cs[0].center_t - 5.5).abs() < 1e-6, "center = {}", cs[0].center_t);
    assert_eq!(cs[0].cover_from, CoverFrom::Sharpest);
    assert_ne!(cs[0].flags & flag::SHARPENED, 0);
    assert!(cs[0].start_t >= -1e-9 && cs[0].end_t <= 12.0 + 1e-9);
}

#[test]
fn sharpest_static_scene_keeps_center() {
    // 整窗方差都低(静止画面)→ 放弃微调
    let mut p = FakeSharp { peak_t: 6.0, peak_var: 5.0, base_var: 5.0 };
    let mut probes = Probes { luma: None, sharpness: Some(&mut p) };
    let out = pick(&media(12.0), &bylength(3.0, 0.0, 1), &mut XorShift64::new(1), &mut probes);
    let cs = picked(&out).0;
    assert!((cs[0].center_t - 6.0).abs() < 1e-9);
    assert_eq!(cs[0].cover_from, CoverFrom::Center);
    assert_eq!(cs[0].flags & flag::SHARPENED, 0);
}

#[test]
fn sharpest_center_already_sharpest_keeps_center() {
    // 峰就在 center 本身 → 不挪
    let mut p = FakeSharp { peak_t: 6.0, peak_var: 200.0, base_var: 10.0 };
    let mut probes = Probes { luma: None, sharpness: Some(&mut p) };
    let out = pick(&media(12.0), &bylength(3.0, 0.0, 1), &mut XorShift64::new(1), &mut probes);
    let cs = picked(&out).0;
    assert!((cs[0].center_t - 6.0).abs() < 1e-9);
    assert_eq!(cs[0].cover_from, CoverFrom::Center);
}

#[test]
fn sharpest_flat_scene_above_threshold_keeps_center() {
    // 平坦但高于阈值(无更优帧)→ 不挪(D9:峰值须严格优于 center)
    let mut p = FakeSharp { peak_t: 100.0, peak_var: 70.0, base_var: 70.0 };
    let mut probes = Probes { luma: None, sharpness: Some(&mut p) };
    let out = pick(&media(12.0), &bylength(3.0, 0.0, 1), &mut XorShift64::new(1), &mut probes);
    let cs = picked(&out).0;
    assert!((cs[0].center_t - 6.0).abs() < 1e-9);
}

#[test]
fn sharpest_clamps_to_window_bounds() {
    // T=9、锚点3=7.2:峰在 7.7(安全区外)→ center 收到 safe_hi=7.5,窗不越界
    let mut p = FakeSharp { peak_t: 7.7, peak_var: 200.0, base_var: 10.0 };
    let mut probes = Probes { luma: None, sharpness: Some(&mut p) };
    let out = pick(&media(9.0), &fixed3(3.0, 0.0), &mut XorShift64::new(1), &mut probes);
    let cs = picked(&out).0;
    assert!((cs[2].center_t - 7.5).abs() < 1e-6, "center3 = {}", cs[2].center_t);
    assert!(cs[2].end_t <= 9.0 + 1e-9);
    // 锚点1/2 整窗皆低方差 → 不动
    assert!((cs[0].center_t - 1.8).abs() < 1e-9);
    assert!((cs[1].center_t - 4.5).abs() < 1e-9);
}

#[test]
fn find_sharpest_off_does_not_probe() {
    let mut p = PanicSharp;
    let mut probes = Probes { luma: None, sharpness: Some(&mut p) };
    let params = QuickParams { find_sharpest: false, ..fixed3(3.0, 0.0) };
    let out = pick(&media(9.0), &params, &mut XorShift64::new(1), &mut probes);
    assert_eq!(picked(&out).0.len(), 3); // 不 panic 即通过
}

#[test]
fn cliplet_count_matches_pick() {
    // D26:导出端零探测预知总数,口径必须与 pick() 逐字一致
    use tolive_core::quick_pick::cliplet_count;
    let cases: Vec<(f64, CountMode, f64)> = vec![
        (2.9, CountMode::Fixed3, 3.0),                  // SkippedTooShort → 0
        (3.0, CountMode::Fixed3, 3.0),                  // 退化 1 张
        (8.9, CountMode::Fixed3, 3.0),                  // T < 3W → 1
        (9.0, CountMode::Fixed3, 3.0),                  // T = 3W → 3
        (120.0, CountMode::Fixed3, 3.0),                // → 3
        (2.9, CountMode::ByLength { max_n: 5 }, 3.0),   // → 0
        (10.0, CountMode::ByLength { max_n: 5 }, 3.0),  // 恒 1
        (10.1, CountMode::ByLength { max_n: 5 }, 3.0),  // ceil(0.84) = 1
        (60.0, CountMode::ByLength { max_n: 5 }, 3.0),  // ceil(5) = 5(§14.1)
        (144.0, CountMode::ByLength { max_n: 5 }, 3.0), // ceil(12) 封顶 5
    ];
    for (t, mode, win) in cases {
        let params = QuickParams { window_w: win, jitter: 0.0, mode, ..QuickParams::default() };
        let out = pick(&media(t), &params, &mut XorShift64::new(1), &mut Probes::none());
        let n = match out {
            PickOutcome::Picked { cliplets, .. } => cliplets.len(),
            PickOutcome::SkippedTooShort => 0,
        };
        assert_eq!(cliplet_count(mode, win, t), n, "t={t} mode={mode:?}");
    }
}
