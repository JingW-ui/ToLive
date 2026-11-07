//! 固定算法的随机源:xorshift64*。
//!
//! 不依赖外部 crate、跨平台逐位一致:Δ=0 时算法不触随机(同参同果),
//! Δ>0 时同种子序列完全可复现,满足 PRD §14.1 的两条抖动验收。

/// xorshift64*(Marsaglia),状态非零即满周期。
#[derive(Debug, Clone)]
pub struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    /// 以种子构造;种子 0 会使序列退化为全零,替换为固定非零常数。
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    /// 原始 64bit 输出(合成器 fuzz 等测试场景直接取字节用)
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// [0, 1) 均匀分布
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// [lo, hi) 均匀分布
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }
}

impl Default for XorShift64 {
    fn default() -> Self {
        // 固定默认种子(asc 码 "ToLive" 拼入低位),保证 Default 也确定
        Self::new(0x546F_4C69_7665_0001)
    }
}
