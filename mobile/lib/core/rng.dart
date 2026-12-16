/// 固定算法的随机源:xorshift64*(Marsaglia)。
///
/// Dart 移植(crates/tolive-core/src/rng.rs 逐位对齐):依赖 Dart VM 的 64 位
/// 补码 int 包装语义,`>>>` 对应 Rust 的 u64 逻辑右移。Δ=0 时算法不触随机,
/// Δ>0 时同种子序列跨平台完全可复现(PRD §14.1)。
class XorShift64 {
  int _state;

  XorShift64(int seed)
      : _state = seed == 0 ? 0x9E3779B97F4A7C15 : seed;

  /// 与 Rust Default 一致:asc 码 "ToLive" 拼入低位,Default 也确定。
  XorShift64.defaultSeed() : this(0x546F4C6976650001);

  /// 原始 64bit 输出。
  int nextU64() {
    var x = _state;
    x ^= x >>> 12;
    x ^= x << 25; // Dart int 左移自然回卷到 64 位
    x ^= x >>> 27;
    _state = x;
    return x * 0x2545F4914F6CDD1D; // 包装乘法
  }

  /// [0, 1) 均匀分布(53bit 尾数,双精度精确)。
  double nextF64() => (nextU64() >>> 11) / (1 << 53);

  /// [lo, hi) 均匀分布。
  double range(double lo, double hi) => lo + (hi - lo) * nextF64();
}
