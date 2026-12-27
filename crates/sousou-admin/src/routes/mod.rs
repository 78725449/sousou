//! 非 console 路由（§3.7 接入层目标布局）：payments / dashboard / index / webapp /
//! traffic / observability / crawler。
//!
//! 每个文件只做「解析请求 → 调下层 → 返回」；业务在 `console/` 或更下层。
//! `lib.rs` 的 `build_admin_router` 从 `crate::routes::*` 取 handler。

pub mod crawler;
pub mod dashboard;
pub mod index;
pub mod observability;
pub mod payments;
pub mod traffic;
pub mod webapp;

pub(crate) use crawler::*;
pub(crate) use dashboard::*;
pub(crate) use index::*;
pub(crate) use observability::*;
pub(crate) use payments::*;
pub(crate) use traffic::*;
pub(crate) use webapp::*;
