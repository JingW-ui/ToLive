//! tolive-mp:动态照片合成器。
//!
//! M1.5 落地安卓档(PRD §9.2):封面 JPEG 注入 XMP APP1、尾部追加 MP4 段,
//! 单文件 `<name>.jpg` 输出;`MicroVideoOffset` / `Item:Length` 按实测字节自算
//! (PRD 禁止盲抄脚本拼接)。苹果档(HEIC + MOV)随 M5 落地。
//! 字段映射的规格裁定见 docs/dev-decisions.md D10。

pub mod compose;
pub mod ffmpeg;
pub mod jpeg;
pub mod vivo;
pub mod xmp;

pub use compose::{compose_motion_photo_jpg, split_motion_photo_jpg, ComposeError};
pub use vivo::{attach_vivo_uuid_box, compose_vivo_cover, livephoto_id, vivo_payload};
