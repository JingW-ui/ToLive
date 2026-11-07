//! tolive.json sidecar(PRD §10.2):精选旗标持久化,人可读,与源文件同目录。
//!
//! 位置 `<源目录>/.tolive/<文件名>.json`;字段与 PRD §10.2 示例一致(snake_case)。
//! 规则:快速模式不写 sidecar;精选模式每次变更防抖落盘,重启/重扫原位恢复(§14.2)。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SidecarFlag {
    pub id: String,
    pub center_t: f64,
    pub start_t: f64,
    pub end_t: f64,
    pub cover_from: String,
    pub jitter_applied: f64,
    pub marked_junk: bool,
}

impl Default for SidecarFlag {
    fn default() -> Self {
        Self {
            id: String::new(),
            center_t: 0.0,
            start_t: 0.0,
            end_t: 0.0,
            cover_from: "center".into(),
            jitter_applied: 0.0,
            marked_junk: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Sidecar {
    pub source: String,
    pub source_sha256: Option<String>,
    pub duration: f64,
    pub window_default: f64,
    pub flags: Vec<SidecarFlag>,
    pub updated_at: i64,
}

/// sidecar 路径:`<源目录>/.tolive/<文件名>.json`
pub fn sidecar_path(src: &Path) -> PathBuf {
    let dir = src.parent().unwrap_or(Path::new("."));
    let name = src.file_name().unwrap_or_default().to_string_lossy().into_owned();
    dir.join(".tolive").join(format!("{name}.json"))
}

pub fn load(src: &Path) -> Option<Sidecar> {
    let text = std::fs::read_to_string(sidecar_path(src)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save(src: &Path, s: &Sidecar) -> Result<(), String> {
    let p = sidecar_path(src);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建 .tolive 目录失败:{e}"))?;
    }
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(p, text).map_err(|e| format!("写 sidecar 失败:{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_roundtrip() {
        let dir = std::env::temp_dir().join(format!("tolive_sc_{}", std::process::id()));
        let src = dir.join("跳台_01.mp4");
        std::fs::create_dir_all(&dir).unwrap();
        let sc = Sidecar {
            source: "跳台_01.mp4".into(),
            source_sha256: None,
            duration: 9.2,
            window_default: 3.0,
            flags: vec![SidecarFlag {
                id: "f1".into(),
                center_t: 4.123,
                start_t: 2.623,
                end_t: 5.623,
                cover_from: "sharpest".into(),
                jitter_applied: 0.31,
                marked_junk: false,
            }],
            updated_at: 1_700_000_000,
        };
        save(&src, &sc).unwrap();
        // §10.2:落点在 <目录>/.tolive/<文件名>.json
        assert!(src.parent().unwrap().join(".tolive").join("跳台_01.mp4.json").exists());
        let back = load(&src).unwrap();
        assert_eq!(back, sc);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_sidecar_is_none() {
        assert!(load(Path::new("Z:/definitely/missing.mp4")).is_none());
    }
}
