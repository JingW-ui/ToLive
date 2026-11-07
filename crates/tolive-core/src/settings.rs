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
    }

    fn path() -> PathBuf {
        tolive_home().join("settings.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path()).unwrap_or_default()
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
