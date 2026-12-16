/// 快速选段算法边界单测 —— 与 Rust `tests/quick_pick.rs` 一一对应的对拍套件。
library;

import 'package:flutter_test/flutter_test.dart';

import 'package:tolive/core/quick_pick.dart';
import 'package:tolive/core/rng.dart';

// ---------- 夹具 ----------

MediaInfo media(double t) => MediaInfo(t);

QuickParams fixed3(double windowW, double jitter) => QuickParams(
      windowW: windowW,
      jitter: jitter,
    );

QuickParams bylength(double windowW, double jitter, int maxN) => QuickParams(
      windowW: windowW,
      jitter: jitter,
      mode: ByLength(maxN),
    );

/// 前段黑帧、之后恒定亮度的假亮度探针
class BlackHeadLuma extends LumaProbe {
  final double blackEnd;
  final double normal;
  BlackHeadLuma(this.blackEnd, this.normal);

  @override
  Future<double> meanLuma(double t, double span) async {
    final hi = t + span;
    final black = (blackEnd < hi ? blackEnd : hi) - t;
    final norm = black < 0.0 ? 0.0 : (span - black < 0.0 ? 0.0 : span - black);
    return norm * normal / span;
  }
}

/// 在 peakT 附近(±0.05s)有方差峰的假清晰度探针
class FakeSharp extends SharpnessProbe {
  final double peakT;
  final double peakVar;
  final double baseVar;
  FakeSharp(this.peakT, this.peakVar, this.baseVar);

  @override
  Future<double> laplacianVariance(double t) async =>
      (t - peakT).abs() < 0.05 ? peakVar : baseVar;
}

class PanicLuma extends LumaProbe {
  @override
  Future<double> meanLuma(double t, double span) async =>
      throw StateError('luma probe should not be called');
}

class PanicSharp extends SharpnessProbe {
  @override
  Future<double> laplacianVariance(double t) async =>
      throw StateError('sharpness probe should not be called');
}

Picked picked(PickOutcome out) {
  if (out is Picked) return out;
  throw StateError('expected Picked, got SkippedTooShort');
}

List<double> centers(List<Cliplet> cs) => cs.map((c) => c.centerT).toList();

// ---------- 跳过与边界(§14.1) ----------

void main() {
  test('too_short_is_skipped', () async {
    final out = await pick(media(2.9), fixed3(3.0, 0.6), XorShift64(1), const Probes.none());
    expect(out, isA<SkippedTooShort>());
  });

  test('boundary_3s_yields_one', () async {
    // T=3.0, W=3.0 → 窗 [0,3] 恰好装下 1 张(§14.1 边界值)
    final out = await pick(media(3.0), fixed3(3.0, 0.0), XorShift64(1), const Probes.none());
    final cs = picked(out).cliplets;
    expect(cs.length, 1);
    expect((cs[0].startT - 0.0).abs() < 1e-9 && (cs[0].endT - 3.0).abs() < 1e-9, isTrue);
  });

  test('window_shrinks_when_shorter_than_window', () async {
    // D7:T=3.5 < W=4.0 → 整条收缩为窗
    final out = await pick(media(3.5), fixed3(4.0, 0.0), XorShift64(1), const Probes.none());
    final p = picked(out);
    expect(p.cliplets.length, 1);
    expect(p.degraded, isTrue);
    expect((p.cliplets[0].windowW - 3.5).abs() < 1e-9, isTrue);
    expect(p.cliplets[0].startT >= -1e-9 && p.cliplets[0].endT <= 3.5 + 1e-9, isTrue);
  });

  test('edge_t_equals_w_plus_eps_does_not_panic', () async {
    // §14.1:T = W + 0.1 不抛错、窗不越界
    final out = await pick(media(3.1), fixed3(3.0, 1.5), XorShift64(7), const Probes.none());
    final cs = picked(out).cliplets;
    expect(cs.length, 1);
    expect(cs[0].startT >= -1e-9 && cs[0].endT <= 3.1 + 1e-9, isTrue);
  });

  // ---------- 张数策略(§14.1) ----------

  test('fixed3_does_not_grow_with_length', () async {
    for (final t in [9.0, 60.0, 300.0]) {
      final out = await pick(media(t), fixed3(3.0, 0.0), XorShift64(1), const Probes.none());
      final p = picked(out);
      expect(p.cliplets.length, 3, reason: 'T=$t');
      expect(p.degraded, isFalse, reason: 'T=$t');
    }
  });

  test('fixed3_degrades_to_one_below_3w', () async {
    // D1:装不下 3 窗直接退化 1 张(不阶梯到 2)
    for (final t in [5.0, 8.9]) {
      final out = await pick(media(t), fixed3(3.0, 0.0), XorShift64(1), const Probes.none());
      final p = picked(out);
      expect(p.cliplets.length, 1, reason: 'T=$t');
      expect(p.degraded, isTrue, reason: 'T=$t');
    }
  });

  test('bylength_counts_match_acceptance', () async {
    // §14.1:15→2、30→3、60→5、300→8(D5:ceil(T/12))
    final cases = [
      (10.0, 1),
      (11.0, 1),
      (12.0, 1),
      (15.0, 2),
      (24.0, 2),
      (30.0, 3),
      (36.0, 3),
      (60.0, 5),
      (300.0, 8),
    ];
    for (final (t, expectN) in cases) {
      final out = await pick(
          media(t), bylength(3.0, 0.0, 8), XorShift64(1), const Probes.none());
      final p = picked(out);
      expect(p.cliplets.length, expectN, reason: 'T=$t');
      expect(p.degraded, isFalse, reason: 'bylength never reports degraded, T=$t');
    }
  });

  test('bylength_cap_is_configurable', () async {
    var out = await pick(media(300.0), bylength(3.0, 0.0, 12), XorShift64(1), const Probes.none());
    expect(picked(out).cliplets.length, 12, reason: '封顶改 12 后 300s → 12');

    out = await pick(media(300.0), bylength(3.0, 0.0, 3), XorShift64(1), const Probes.none());
    expect(picked(out).cliplets.length, 3, reason: '封顶改 3 后长视频也只出 3');
  });

  // ---------- 锚点公式(D5:以 §6.2 为基准) ----------

  test('anchors_follow_uniform_20_80_formula', () async {
    var out = await pick(media(300.0), fixed3(3.0, 0.0), XorShift64(1), const Probes.none());
    final expects = [60.0, 150.0, 240.0];
    for (var i = 0; i < expects.length; i++) {
      expect((centers(picked(out).cliplets)[i] - expects[i]).abs() < 1e-9, isTrue,
          reason: 'center ${centers(picked(out).cliplets)[i]} != ${expects[i]}');
    }

    out = await pick(media(9.0), fixed3(3.0, 0.0), XorShift64(1), const Probes.none());
    final expects9 = [1.8, 4.5, 7.2];
    for (var i = 0; i < expects9.length; i++) {
      expect((centers(picked(out).cliplets)[i] - expects9[i]).abs() < 1e-9, isTrue,
          reason: 'center ${centers(picked(out).cliplets)[i]} != ${expects9[i]}');
    }

    // 单张取中点
    out = await pick(media(5.0), fixed3(3.0, 0.0), XorShift64(1), const Probes.none());
    expect((picked(out).cliplets[0].centerT - 2.5).abs() < 1e-9, isTrue);
  });

  // ---------- 抖动(§14.1) ----------

  test('jitter_keeps_center_within_anchor_plus_delta_and_bounds', () async {
    // T=9 是最紧的合法样本:锚点 7.2 + Δ=0.6 会顶到窗界(D6 交集 clamp 的回归)
    final params = fixed3(3.0, 0.6);
    final anchors = [1.8, 4.5, 7.2];
    final rng = XorShift64(42);
    List<double>? first;
    var allSame = true;
    for (var run = 0; run < 500; run++) {
      final out = await pick(media(9.0), params, rng, const Probes.none());
      final cs = picked(out).cliplets;
      expect(cs.length, 3);
      final csCenters = centers(cs);
      for (var i = 0; i < csCenters.length; i++) {
        final a = anchors[i];
        final c = csCenters[i];
        expect(c >= a - 0.6 - 1e-9 && c <= a + 0.6 + 1e-9, isTrue,
            reason: 'run $run: center $c outside ±Δ of anchor $a');
        expect(c >= 1.5 - 1e-9 && c <= 7.5 + 1e-9, isTrue,
            reason: 'run $run: center $c outside safe region');
        expect(cs[i].startT >= -1e-9 && cs[i].endT <= 9.0 + 1e-9, isTrue,
            reason: 'run $run: window out of bounds');
      }
      if (first == null) {
        first = csCenters;
      } else {
        if (!listEq(first, csCenters)) allSame = false;
      }
    }
    expect(allSame, isFalse, reason: '500 次抖动全相同,方差为 0');
  });

  test('delta_zero_is_deterministic_across_seeds', () async {
    // §14.1:Δ=0 完全确定、可复现(种子不影响结果)
    final params = fixed3(3.0, 0.0);
    final a = await pick(media(47.0), params, XorShift64(999), const Probes.none());
    final b = await pick(media(47.0), params, XorShift64(0xdeadbeef), const Probes.none());
    expect(a, equals(b));
  });

  // ---------- 跳黑帧(§14.1 / D8) ----------

  test('black_head_pushes_center_right_within_cap', () async {
    // T=20:黑到 5.0s,之后亮度 0.3;锚点1=4.0 应右移到首个正常点,且 ≤ T×0.45=9
    final probes = Probes(luma: BlackHeadLuma(5.0, 0.3));
    final out = await pick(media(20.0), fixed3(3.0, 0.0), XorShift64(1), probes);
    final cs = picked(out).cliplets;
    expect((cs[0].centerT - 4.9).abs() < 1e-6, isTrue, reason: 'center1 = ${cs[0].centerT}');
    expect(cs[0].centerT <= 20.0 * 0.45 + 1e-9, isTrue);
    // 锚点2=10、锚点3=16 已在正常区,不动
    expect((cs[1].centerT - 10.0).abs() < 1e-9, isTrue);
    expect((cs[2].centerT - 16.0).abs() < 1e-9, isTrue);
  });

  test('black_head_no_normal_point_within_cap_keeps_center', () async {
    // T=9:黑到 5.5s,cap=4.05 内无正常点 → 不动(不瞎推)
    final probes = Probes(luma: BlackHeadLuma(5.5, 0.3));
    final out = await pick(media(9.0), fixed3(3.0, 0.0), XorShift64(1), probes);
    final cs = picked(out).cliplets;
    expect((cs[0].centerT - 1.8).abs() < 1e-9, isTrue);
  });

  test('skip_black_off_does_not_probe', () async {
    final probes = Probes(luma: PanicLuma());
    final params = QuickParams(skipBlack: false, windowW: 3.0, jitter: 0.0);
    final out = await pick(media(9.0), params, XorShift64(1), probes);
    expect(picked(out).cliplets.length, 3); // 不抛即通过
  });

  // ---------- 寻最清晰帧(§14.1 / D9) ----------

  test('sharpest_moves_center_to_variance_peak', () async {
    // 「中心糊、±0.4s 锐」样本:center 6.0 处 var 10,5.5 处 var 200 → center 移到 5.5
    final probes = Probes(sharpness: FakeSharp(5.5, 200.0, 10.0));
    final out = await pick(media(12.0), bylength(3.0, 0.0, 1), XorShift64(1), probes);
    final cs = picked(out).cliplets;
    expect(cs.length, 1);
    expect((cs[0].centerT - 5.5).abs() < 1e-6, isTrue, reason: 'center = ${cs[0].centerT}');
    expect(cs[0].coverFrom, CoverFrom.sharpest);
    expect(cs[0].flags & Flag.sharpened != 0, isTrue);
    expect(cs[0].startT >= -1e-9 && cs[0].endT <= 12.0 + 1e-9, isTrue);
  });

  test('sharpest_static_scene_keeps_center', () async {
    // 整窗方差都低(静止画面)→ 放弃微调
    final probes = Probes(sharpness: FakeSharp(6.0, 5.0, 5.0));
    final out = await pick(media(12.0), bylength(3.0, 0.0, 1), XorShift64(1), probes);
    final cs = picked(out).cliplets;
    expect((cs[0].centerT - 6.0).abs() < 1e-9, isTrue);
    expect(cs[0].coverFrom, CoverFrom.center);
    expect(cs[0].flags & Flag.sharpened, 0);
  });

  test('sharpest_center_already_sharpest_keeps_center', () async {
    // 峰就在 center 本身 → 不挪
    final probes = Probes(sharpness: FakeSharp(6.0, 200.0, 10.0));
    final out = await pick(media(12.0), bylength(3.0, 0.0, 1), XorShift64(1), probes);
    final cs = picked(out).cliplets;
    expect((cs[0].centerT - 6.0).abs() < 1e-9, isTrue);
    expect(cs[0].coverFrom, CoverFrom.center);
  });

  test('sharpest_flat_scene_above_threshold_keeps_center', () async {
    // 平坦但高于阈值(无更优帧)→ 不挪(D9:峰值须严格优于 center)
    final probes = Probes(sharpness: FakeSharp(100.0, 70.0, 70.0));
    final out = await pick(media(12.0), bylength(3.0, 0.0, 1), XorShift64(1), probes);
    final cs = picked(out).cliplets;
    expect((cs[0].centerT - 6.0).abs() < 1e-9, isTrue);
  });

  test('sharpest_clamps_to_window_bounds', () async {
    // T=9、锚点3=7.2:峰在 7.7(安全区外)→ center 收到 safeHi=7.5,窗不越界
    final probes = Probes(sharpness: FakeSharp(7.7, 200.0, 10.0));
    final out = await pick(media(9.0), fixed3(3.0, 0.0), XorShift64(1), probes);
    final cs = picked(out).cliplets;
    expect((cs[2].centerT - 7.5).abs() < 1e-6, isTrue, reason: 'center3 = ${cs[2].centerT}');
    expect(cs[2].endT <= 9.0 + 1e-9, isTrue);
    // 锚点1/2 整窗皆低方差 → 不动
    expect((cs[0].centerT - 1.8).abs() < 1e-9, isTrue);
    expect((cs[1].centerT - 4.5).abs() < 1e-9, isTrue);
  });

  test('find_sharpest_off_does_not_probe', () async {
    final probes = Probes(sharpness: PanicSharp());
    final params = QuickParams(findSharpest: false, windowW: 3.0, jitter: 0.0);
    final out = await pick(media(9.0), params, XorShift64(1), probes);
    expect(picked(out).cliplets.length, 3); // 不抛即通过
  });

  test('cliplet_count_matches_pick', () async {
    // D26:导出端零探测预知总数,口径必须与 pick() 逐字一致
    final cases = <(double, CountMode, double)>[
      (2.9, const Fixed3(), 3.0), // SkippedTooShort → 0
      (3.0, const Fixed3(), 3.0), // 退化 1 张
      (8.9, const Fixed3(), 3.0), // T < 3W → 1
      (9.0, const Fixed3(), 3.0), // T = 3W → 3
      (120.0, const Fixed3(), 3.0), // → 3
      (2.9, const ByLength(5), 3.0), // → 0
      (10.0, const ByLength(5), 3.0), // 恒 1
      (10.1, const ByLength(5), 3.0), // ceil(0.84) = 1
      (60.0, const ByLength(5), 3.0), // ceil(5) = 5(§14.1)
      (144.0, const ByLength(5), 3.0), // ceil(12) 封顶 5
    ];
    for (final (t, mode, win) in cases) {
      final params = QuickParams(windowW: win, jitter: 0.0, mode: mode);
      final out = await pick(media(t), params, XorShift64(1), const Probes.none());
      final n = out.length;
      expect(clipletCount(mode, win, t), n, reason: 't=$t');
    }
  });
}

bool listEq(List<double> a, List<double> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}
