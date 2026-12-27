//! 品牌（已下沉到 `sousou-core::brand`）。
//!
//! 这里只做 re-export。品牌不再是进程内全局快照：解析链路是
//! **BOT → 绑定 → 菜单 → 品牌**，见 `sousou_core::brand::{primary_brand, brand_for_bot}`。
//! 运行时上下文的 `brand` 由 `crate::menu::resolve_brand(&ctx)` 按菜单解析后写入
//! （`handlers::runtime::live_ctx`）。

pub use sousou_core::brand::*;
