//! 共享类型:快速选段的输入输出与 Cliplet 描述(PRD §3 / §10)。

/// Cliplet 标志位(对应库表 `cliplet.flags`,PRD §10.1)
pub mod flag {
    /// 用户手动微调过
    pub const USER_ADJUSTED: u8 = 0b001;
    /// 寻最清晰帧命中过
    pub const SHARPENED: u8 = 0b010;
    /// 被标为废段
    pub const MARKED_JUNK: u8 = 0b100;
}

/// 张数策略(PRD §6.3,v0.3-rc2 定稿)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountMode {
    /// 固定 3 张(出厂默认):装不下 3 窗则退化 1 张(dev-decisions D1)
    Fixed3,
    /// 按长度递增:T ≤ 10s 恒 1 张,否则 clamp(ceil(T/12), 1, max_n)(dev-decisions D5)
    ByLength {
        /// 封顶张数,可调 3~12
        max_n: u32,
    },
}

/// 快速模式参数面板(PRD §6.1)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuickParams {
    /// 窗宽 W(秒),可选 2.0 / 3.0 / 4.0
    pub window_w: f64,
    /// 抖动 Δ(秒),0.0 ~ 1.5;0 = 完全固定、跨种子可复现
    pub jitter: f64,
    /// 张数策略
    pub mode: CountMode,
    /// 跳黑帧
    pub skip_black: bool,
    /// 寻最清晰帧
    pub find_sharpest: bool,
}

impl Default for QuickParams {
    fn default() -> Self {
        Self {
            window_w: 3.0,
            jitter: 0.6,
            mode: CountMode::Fixed3,
            skip_black: true,
            find_sharpest: true,
        }
    }
}

/// 扫描阶段产出的媒体最小描述(只读;字段随 M2 扩充)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MediaInfo {
    /// 源时长(秒)
    pub duration: f64,
}

impl MediaInfo {
    pub fn new(duration: f64) -> Self {
        Self { duration }
    }
}

/// 封面取帧来源
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverFrom {
    /// 中心帧
    Center,
    /// 寻最清晰帧命中
    Sharpest,
}

/// 动图单元:只存描述不存像素,导出时才切(PRD §3)
#[derive(Debug, Clone, PartialEq)]
pub struct Cliplet {
    /// 中心帧时刻(秒)
    pub center_t: f64,
    /// 窗起点(秒)
    pub start_t: f64,
    /// 窗终点(秒)
    pub end_t: f64,
    /// 实际窗宽(秒;T < W 时收缩为 T,dev-decisions D7)
    pub window_w: f64,
    /// 封面取帧来源
    pub cover_from: CoverFrom,
    /// 标志位,见 [`flag`]
    pub flags: u8,
}

/// 单个媒体在快速模式下的产出
#[derive(Debug, Clone, PartialEq)]
pub enum PickOutcome {
    /// T < 3.0,整条跳过(计入「已忽略」)
    SkippedTooShort,
    /// 产出 N 张;`degraded` 表示固定 3 张模式下装不下 3 窗、退化 1 张
    Picked {
        cliplets: Vec<Cliplet>,
        degraded: bool,
    },
}

impl PickOutcome {
    /// 本媒体的 Cliplet 张数(跳过为 0)
    pub fn len(&self) -> usize {
        match self {
            PickOutcome::SkippedTooShort => 0,
            PickOutcome::Picked { cliplets, .. } => cliplets.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
