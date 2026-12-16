/// 快速模式选段算法(PRD §6)—— Dart 移植,与 crates/tolive-core/src/quick_pick.rs
/// 逐字对齐;测试用例与 Rust `tests/quick_pick.rs` 一一对应(见 test/quick_pick_test.dart)。
///
/// 纯逻辑、零 IO:亮度/清晰度探测经 [LumaProbe]/[SharpnessProbe] 注入;Δ=0 时不触
/// 随机,同参同果。
library;

import 'rng.dart';

/// 短于该时长(秒)整条跳过(PRD §6.2)
const double minDuration = 3.0;
/// 开头黑帧判定:平均亮度阈值(8bit 归一)
const double blackLumaThreshold = 0.08;
/// 开头黑帧判定的扫描跨度(秒)
const double blackScanSpan = 2.0;
/// 跳黑右移 center 的封顶比例:不超过 T×0.45(PRD §6.4)
const double blackCenterCapRatio = 0.45;
/// 首个正常亮度点的扫描步长(秒)
const double lumaScanStep = 0.1;
/// 亮度探针单次采样的跨度(秒)
const double lumaSampleSpan = 0.2;
/// 寻最清晰帧的搜索半径(秒)
const double sharpSearchRadius = 0.5;
/// 寻最清晰帧的等距采样数
const int sharpSampleCount = 7;
/// 峰值拉普拉斯方差低于该值视为静止画面,放弃微调(0-255 像素尺度;M6 校准)
const double sharpMinVariance = 60.0;
/// 亮度批量采样的步数/批(D26 口径;Dart 端探针走平台通道,批量同样省往返)
const int lumaBatchSteps = 30;

const double _eps = 1e-9;

/// 纯 double clamp(num.clamp 返回 num,避免处处 toDouble;语义与 Rust clamp 一致)
double _clampD(double v, double lo, double hi) =>
    v < lo ? lo : (v > hi ? hi : v);

int _clampI(int v, int lo, int hi) => v < lo ? lo : (v > hi ? hi : v);

/// Cliplet 标志位(PRD §10.1)
class Flag {
  /// 用户手动微调过
  static const int userAdjusted = 0x1;
  /// 寻最清晰帧命中过
  static const int sharpened = 0x2;
  /// 被标为废段
  static const int markedJunk = 0x4;
}

/// 张数策略(PRD §6.3)
sealed class CountMode {
  const CountMode();
}

/// 固定 3 张(出厂默认):装不下 3 窗则退化 1 张(dev-decisions D1)
class Fixed3 extends CountMode {
  const Fixed3();
}

/// 按长度递增:T ≤ 10s 恒 1 张,否则 clamp(ceil(T/12), 1, maxN)(dev-decisions D5)
class ByLength extends CountMode {
  /// 封顶张数,可调 3~12
  final int maxN;
  const ByLength(this.maxN);
}

/// 快速模式参数(PRD §6.1)
class QuickParams {
  /// 窗宽 W(秒),可选 2.0 / 3.0 / 4.0
  final double windowW;
  /// 抖动 Δ(秒),0.0 ~ 1.5;0 = 完全固定、跨种子可复现
  final double jitter;
  /// 张数策略
  final CountMode mode;
  /// 跳黑帧
  final bool skipBlack;
  /// 寻最清晰帧
  final bool findSharpest;

  const QuickParams({
    this.windowW = 3.0,
    this.jitter = 0.6,
    this.mode = const Fixed3(),
    this.skipBlack = true,
    this.findSharpest = true,
  });
}

/// 扫描阶段产出的媒体最小描述
class MediaInfo {
  /// 源时长(秒)
  final double duration;
  const MediaInfo(this.duration);
}

/// 封面取帧来源
enum CoverFrom { center, sharpest }

/// 动图单元:只存描述不存像素,导出时才切(PRD §3)
class Cliplet {
  /// 中心帧时刻(秒)
  final double centerT;
  /// 窗起点(秒)
  final double startT;
  /// 窗终点(秒)
  final double endT;
  /// 实际窗宽(秒;T < W 时收缩为 T,dev-decisions D7)
  final double windowW;
  /// 封面取帧来源
  final CoverFrom coverFrom;
  /// 标志位,见 [Flag]
  final int flags;

  const Cliplet({
    required this.centerT,
    required this.startT,
    required this.endT,
    required this.windowW,
    required this.coverFrom,
    required this.flags,
  });

  @override
  bool operator ==(Object other) =>
      other is Cliplet &&
      other.centerT == centerT &&
      other.startT == startT &&
      other.endT == endT &&
      other.windowW == windowW &&
      other.coverFrom == coverFrom &&
      other.flags == flags;

  @override
  int get hashCode => Object.hash(centerT, startT, endT, windowW, coverFrom, flags);
}

/// 单个媒体在快速模式下的产出
sealed class PickOutcome {
  const PickOutcome();
  /// 本媒体的 Cliplet 张数(跳过为 0)
  int get length => switch (this) {
        SkippedTooShort() => 0,
        Picked(:final cliplets) => cliplets.length,
      };
  bool get isEmpty => length == 0;
}

/// T < 3.0,整条跳过(计入「已忽略」)
class SkippedTooShort extends PickOutcome {
  const SkippedTooShort();
}

/// 产出 N 张;[degraded] 表示固定 3 张模式下装不下 3 窗、退化 1 张
class Picked extends PickOutcome {
  final List<Cliplet> cliplets;
  final bool degraded;
  const Picked(this.cliplets, {required this.degraded});

  @override
  bool operator ==(Object other) =>
      other is Picked &&
      other.degraded == degraded &&
      other.cliplets.length == cliplets.length &&
      List.generate(
        cliplets.length,
        (i) => other.cliplets[i] == cliplets[i],
      ).every((v) => v);

  @override
  int get hashCode => Object.hash(Object.hashAll(cliplets), degraded);
}

/// 亮度探针:(t, span) → 8bit 归一均值。Dart 端走平台通道故为异步;
/// 批量默认逐个调,平台实现可合并为一次往返。
abstract class LumaProbe {
  Future<double> meanLuma(double t, double span);

  Future<List<double>> meanLumas(List<(double, double)> samples) async {
    final out = <double>[];
    for (final s in samples) {
      out.add(await meanLuma(s.$1, s.$2));
    }
    return out;
  }
}

/// 清晰度探针:t → 拉普拉斯方差(0-255 尺度)
abstract class SharpnessProbe {
  Future<double> laplacianVariance(double t);

  Future<List<double>> laplacianVariances(List<double> ts) async {
    final out = <double>[];
    for (final t in ts) {
      out.add(await laplacianVariance(t));
    }
    return out;
  }
}

/// 探针容器;为 null 的探针使对应「轻智能」静默跳过
class Probes {
  final LumaProbe? luma;
  final SharpnessProbe? sharpness;
  const Probes({this.luma, this.sharpness});
  const Probes.none() : this();
}

/// 张数 = f(时长, 模式):与 [pick] 内部计数逐字一致,零探测即可算出,
/// 供导出预知进度总数(D26)。短于 [minDuration] 返回 0(与 SkippedTooShort 对齐)。
int clipletCount(CountMode mode, double windowW, double duration) {
  final t = duration;
  if (t < minDuration) {
    return 0;
  }
  return switch (mode) {
    // 固定 3 张:装不下 3 窗(T < 3W)直接退化 1 张,不阶梯(dev-decisions D1)
    Fixed3() => t < 3.0 * windowW ? 1 : 3,
    // 按长度递增:T ≤ 10s 恒 1 张;否则 ceil(T/12) 封顶(dev-decisions D5)
    ByLength(:final maxN) => t <= 10.0
        ? 1
        : _clampI((t / 12.0).ceil(), 1, maxN),
  };
}

/// 对单个媒体执行快速选段,返回 [PickOutcome]。(Dart 端探针异步,管线整体 async)
Future<PickOutcome> pick(
  MediaInfo media,
  QuickParams params,
  XorShift64 rng,
  Probes probes,
) async {
  final t = media.duration;
  if (t < minDuration) {
    return const SkippedTooShort();
  }

  // T < W 时整条收缩为窗(dev-decisions D7)
  final windowW = t < params.windowW ? t : params.windowW;
  final safeLo = windowW / 2.0;
  final safeHi = t - windowW / 2.0;

  // 张数只依赖时长与模式(D26)
  final n = clipletCount(params.mode, params.windowW, t);

  // 锚点:N=1 取中点;否则在 20% ~ 80% 区间均匀铺(§6.2,dev-decisions D5)
  final anchors = n == 1
      ? [t / 2.0]
      : List.generate(
          n,
          (i) => t * 0.20 + (t * 0.80 - t * 0.20) * i / (n - 1),
          growable: false,
        );

  // 跳黑帧:开头 2s 均值低于阈值才触发,一次性预算首个正常亮度点(dev-decisions D8)
  var headDark = false;
  double? firstNormal;
  final luma = probes.luma;
  if (params.skipBlack && luma != null) {
    headDark = await luma.meanLuma(0.0, blackScanSpan < t ? blackScanSpan : t) <
        blackLumaThreshold;
    if (headDark) {
      firstNormal = await _findFirstNormal(luma, t);
    }
  }

  final cliplets = <Cliplet>[];
  for (final a in anchors) {
    final j = params.jitter > 0.0 ? rng.range(-params.jitter, params.jitter) : 0.0;
    // 安全区间 clamp 与 ±Δ 界取交集,交集为空退回安全区间(dev-decisions D6)
    final lo = safeLo > (a - params.jitter) ? safeLo : (a - params.jitter);
    final hi = safeHi < (a + params.jitter) ? safeHi : (a + params.jitter);
    var center = lo <= hi ? _clampD(a + j, lo, hi) : _clampD(a, safeLo, safeHi);

    if (headDark && firstNormal != null && center < firstNormal) {
      center = _clampD(
        _clampD(firstNormal, 0.0, t * blackCenterCapRatio),
        safeLo,
        safeHi,
      );
    }

    var coverFrom = CoverFrom.center;
    var flags = 0;
    final sharpness = probes.sharpness;
    if (params.findSharpest && sharpness != null) {
      final (c, moved) = await sharpestCenter(
          sharpness, center, sharpSearchRadius, safeLo, safeHi);
      if (moved) {
        center = c;
        coverFrom = CoverFrom.sharpest;
        flags |= Flag.sharpened;
      }
    }

    final start = center - windowW / 2.0;
    cliplets.add(Cliplet(
      centerT: center,
      startT: start,
      endT: start + windowW,
      windowW: windowW,
      coverFrom: coverFrom,
      flags: flags,
    ));
  }

  final degraded = params.mode is Fixed3 && n == 1;
  return Picked(cliplets, degraded: degraded);
}

/// 在 [0, T×0.45] 内以固定步长找首个亮度正常点;找不到返回 null(不瞎推,D8)。
/// 按批交给探针(平台实现每批一次往返),批间保留"找到即停"的早退。
Future<double?> _findFirstNormal(LumaProbe probe, double total) async {
  final cap = total * blackCenterCapRatio;
  var t = 0.0;
  while (t <= cap + _eps) {
    final remainingSteps = ((cap + _eps - t) / lumaScanStep).floor() + 1;
    final n = lumaBatchSteps < remainingSteps ? lumaBatchSteps : remainingSteps;
    final ts = List.generate(n, (i) => t + i * lumaScanStep, growable: false);
    final samples = ts.map((ti) => (ti, lumaSampleSpan)).toList(growable: false);
    final values = await probe.meanLumas(samples);
    for (var i = 0; i < ts.length && i < values.length; i++) {
      if (values[i] >= blackLumaThreshold) {
        return ts[i];
      }
    }
    t += n * lumaScanStep;
  }
  return null;
}

/// 采样:以 center 为中点、±radius 等距取 sharpSampleCount 帧,
/// 返回 (最佳偏移, 峰值方差, center 帧方差)。
Future<(double, double, double)> _samplePeak(
  SharpnessProbe probe,
  double center,
  double radius,
) async {
  final mid = sharpSampleCount ~/ 2;
  final ts = List.generate(
    sharpSampleCount,
    (i) => center - radius + 2.0 * radius * i / (sharpSampleCount - 1),
    growable: false,
  );
  final vars = await probe.laplacianVariances(ts);
  var bestOff = 0.0;
  var bestVar = double.negativeInfinity;
  for (var i = 0; i < vars.length; i++) {
    if (vars[i] > bestVar) {
      bestVar = vars[i];
      bestOff = ts[i] - center;
    }
  }
  final centerVar = mid < vars.length ? vars[mid] : double.negativeInfinity;
  return (bestOff, bestVar, centerVar);
}

/// 以 center 为中点、±radius 等距采样,取拉普拉斯方差峰。
/// 移动需同时满足:峰值达静止阈值、严格优于 center 帧、峰不在 center 本身(D9)。
Future<(double, bool)> sharpestCenter(
  SharpnessProbe probe,
  double center,
  double radius,
  double safeLo,
  double safeHi,
) async {
  final (bestOff, bestVar, centerVar) = await _samplePeak(probe, center, radius);
  if (bestVar < sharpMinVariance || bestVar <= centerVar || bestOff.abs() <= _eps) {
    return (center, false);
  }
  final target = _clampD(
    _clampD(center + bestOff, center - radius, center + radius),
    safeLo,
    safeHi,
  );
  return (target, true);
}
