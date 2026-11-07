//! 亮度 / 清晰度探测抽象:算法保持纯逻辑,像素级探测由应用层(FFmpeg 抽帧)实现。

/// 平均亮度探针:返回 [t, t+span] 的平均亮度(0.0~1.0,8bit 归一)。
/// 实现方需自行把采样区间截断到素材时长内。
pub trait LumaProbe {
    fn mean_luma(&mut self, t: f64, span: f64) -> f64;
}

/// 清晰度探针:返回 t 时刻帧的拉普拉斯方差(0-255 像素尺度)。
pub trait SharpnessProbe {
    fn laplacian_variance(&mut self, t: f64) -> f64;
}

/// 探针集合;参数开着但对应探针为 `None` 时,该功能静默跳过。
pub struct Probes<'a> {
    pub luma: Option<&'a mut dyn LumaProbe>,
    pub sharpness: Option<&'a mut dyn SharpnessProbe>,
}

impl Probes<'_> {
    /// 无探针(两个轻智能等价于关闭)
    pub fn none() -> Self {
        Self {
            luma: None,
            sharpness: None,
        }
    }
}
