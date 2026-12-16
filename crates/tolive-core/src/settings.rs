//! 导出设置(`~/.tolive/settings.json`)。
//!
//! 快速模式参数的唯一真值在磁盘上:规则预览与导出都读这里,
//! UI 改动即写盘(PRD §14.1:重启保留,恢复默认才回厂)。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::db::tolive_home;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// 源目录(快速模式与人工精选共用,D15 round2)
    pub src_dir: String,
    /// 导出目录
    pub export_dir: String,
    /// 窗宽 W(秒),2.0 / 3.0 / 4.0
    pub window_w: f64,
    /// 抖动 Δ(秒),0.0 ~ 1.5
    pub jitter: f64,
    /// true = 按长度递增,false = 固定 3 张(出厂默认)
    pub by_length: bool,
    /// 按长度递增的封顶张数,3 ~ 12
    pub max_n: u32,
    /// 跳黑帧(PRD §6.4,出厂默认开)
    pub skip_black: bool,
    /// 寻最清晰帧(PRD §6.4,出厂默认开)
    pub find_sharpest: bool,
    /// 扫描包含子目录(D28:SD 卡整盘拷贝常见 DJI/100MEDIA 结构;出厂默认开)
    pub recursive_scan: bool,
    /// FFmpeg 工具链目录(D29);空 = 自动(环境变量 → PATH → 程序目录)
    pub ffmpeg_dir: String,
    /// 局域网发送端口(D39),默认 47123,固定端口让 Windows 防火墙规则只弹一次
    pub lan_port: u16,
    /// 局域网配对 token(D39);空 = 首次 load() 时生成并写盘,QR 与手机记忆共用
    pub lan_token: String,
    /// 导出完成后自动发送到已连接手机(D39),出厂默认关
    pub auto_send: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            src_dir: String::new(),
            export_dir: String::new(),
            window_w: 3.0,
            jitter: 0.6,
            by_length: false,
            max_n: 8,
            skip_black: true,
            find_sharpest: true,
            recursive_scan: true,
            ffmpeg_dir: String::new(),
            lan_port: 47123,
            lan_token: String::new(),
            auto_send: false,
        }
    }
}

impl Settings {
    /// 收敛到合法区间(非法输入不报错,直接夹回)
    pub fn normalize(&mut self) {
        if !(2.0..=4.0).contains(&self.window_w) {
            self.window_w = self.window_w.clamp(2.0, 4.0);
        }
        self.jitter = self.jitter.clamp(0.0, 1.5);
        self.max_n = self.max_n.clamp(3, 12);
        // 端口收敛到非特权区间,防手改配置把服务弄挂
        if self.lan_port < 1024 {
            self.lan_port = 47123;
        }
    }

    fn path() -> PathBuf {
        tolive_home().join("settings.json")
    }

    /// 重置配对 token(用户主动换手机/怀疑泄露时)
    pub fn reset_token(&mut self) {
        self.lan_token = generate_token();
        self.save().ok();
    }

    pub fn load() -> Self {
        let mut s = Self::load_from(&Self::path()).unwrap_or_default();
        // 配对 token 一次性生成并落盘:之后 QR 与手机记忆共用,换 token 走「重置配对」
        if s.lan_token.is_empty() {
            s.lan_token = generate_token();
            s.save().ok();
        }
        s
    }

    pub fn load_from(path: &std::path::Path) -> Option<Self> {
        let s = std::fs::read_to_string(path).ok()?;
        let mut v: Settings = serde_json::from_str(&s).ok()?;
        v.normalize();
        Some(v)
    }

    pub fn save(&self) -> Result<(), String> {
        Self::save_to(&Self::path(), self)
    }

    pub fn save_to(path: &std::path::Path, s: &Settings) -> Result<(), String> {
        let mut v = s.clone();
        v.normalize();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("建数据目录失败:{e}"))?;
        }
        let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("写 settings.json 失败:{e}"))
    }
}

/// 16 位 hex 配对 token:xorshift 从时间+pid 播种,非密码学强度但够 LAN 门禁用
pub fn generate_token() -> String {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        ^ ((std::process::id() as u64) << 32);
    let mut rng = crate::rng::XorShift64::new(seed ^ 0x9E37_79B9_7F4A_7C15);
    let a = rng.next_u64();
    let b = rng.next_u64();
    format!("{a:08x}{b:08x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_prd_factory() {
        let s = Settings::default();
        assert_eq!(s.window_w, 3.0);
        assert_eq!(s.jitter, 0.6);
        assert!(!s.by_length);
        assert_eq!(s.max_n, 8);
        assert!(s.recursive_scan);
    }

    #[test]
    fn save_load_roundtrip_and_normalize() {
        let dir = std::env::temp_dir().join(format!("tolive_settings_test_{}", std::process::id()));
        let p = dir.join("settings.json");
        let mut s = Settings {
            src_dir: String::new(),
            export_dir: String::new(),
            window_w: 9.9, // 非法 → 收敛到 4.0
            jitter: 2.0,   // 非法 → 收敛到 1.5
            by_length: true,
            max_n: 99, // 非法 → 收敛到 12
            skip_black: false,
            find_sharpest: true,
            recursive_scan: false,
            ffmpeg_dir: String::new(),
            lan_port: 0, // 非法 → 收敛到 47123
            lan_token: String::new(),
            auto_send: true,
        };
        Settings::save_to(&p, &s).unwrap();
        let loaded = Settings::load_from(&p).unwrap();
        s.normalize();
        assert_eq!(loaded, s);
        assert_eq!(loaded.window_w, 4.0);
        assert_eq!(loaded.max_n, 12);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn corrupt_file_falls_back_to_default() {
        // 实现语义:损坏文件 → load_from 返回 None → Settings::load() 兜底默认值
        let dir = std::env::temp_dir().join(format!("tolive_settings_test2_{}", std::process::id()));
        let p = dir.join("settings.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&p, "{oops").unwrap();
        assert!(Settings::load_from(&p).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
