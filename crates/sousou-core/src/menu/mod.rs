//! 「菜单 = 品牌」域：品牌解析链（`resolve`）+ 存储行类型（`store`）。
//!
//! 旧的 `MenuDoc` 页面树契约（`contract.rs` / `rule.rs` / `style.rs`）已按
//! §11 步骤 6 删除：屏幕由命令 flow 现场生成，菜单行只保留品牌配置。

pub mod resolve;
pub mod store;

pub use resolve::*;
pub use store::*;
