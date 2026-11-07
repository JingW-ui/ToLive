//! tolive-core:ToLive 的纯逻辑层。
//!
//! 当前(M1)包含快速模式选段算法;扫描、mp4/djmd 元数据、缩略图调度随 M2 落地。
//!
//! 本 crate 零依赖、零 IO:像素级探测以 trait 注入([`probes`]),随机源用固定算法
//! ([`rng::XorShift64`]),保证 Δ=0 时跨平台逐位可复现(PRD §14.1)。
//! 规格澄清见 `docs/dev-decisions.md`。

pub mod db;
pub mod probes;
pub mod quick_pick;
pub mod rng;
pub mod settings;
pub mod sidecar;
pub mod types;

pub use probes::Probes;
pub use quick_pick::pick;
pub use rng::XorShift64;
pub use types::{flag, Cliplet, CoverFrom, CountMode, MediaInfo, PickOutcome, QuickParams};
