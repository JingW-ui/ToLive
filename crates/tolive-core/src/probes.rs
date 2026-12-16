//! 亮度 / 清晰度探测抽象:算法保持纯逻辑,像素级探测由应用层(FFmpeg 抽帧)实现。

/// 平均亮度探针:返回 [t, t+span] 的平均亮度(0.0~1.0,8bit 归一)。
/// 实现方需自行把采样区间截断到素材时长内。
pub trait LumaProbe {
    fn mean_luma(&mut self, t: f64, span: f64) -> f64;

    /// 批量采样:返回值顺序与 `samples` 一一对应。默认退化为逐个调用;
    /// FFmpeg 实现用一次抽帧流摊薄子进程开销(D26)。
    fn mean_lumas(&mut self, samples: &[(f64, f64)]) -> Vec<f64> {
        samples.iter().map(|s| self.mean_luma(s.0, s.1)).collect()
    }
}

/// 清晰度探针:返回 t 时刻帧的拉普拉斯方差(0-255 像素尺度)。
pub trait SharpnessProbe {
    fn laplacian_variance(&mut self, t: f64) -> f64;

    /// 批量采样:返回值顺序与 `ts` 一一对应。默认退化为逐个调用;
    /// FFmpeg 实现把等距采样点合并为一次抽帧流(D26)。
    fn laplacian_variances(&mut self, ts: &[f64]) -> Vec<f64> {
        ts.iter().map(|t| self.laplacian_variance(*t)).collect()
    }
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
