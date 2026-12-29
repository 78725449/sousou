//! **admin 调用 bot 的稳定契约面（方案 B，2026-12-27）**。
//!
//! `sousou-admin` 是 HTTP 接入层，`sousou-bot` 是 Telegram 接入层。两者本应平级，
//! 但因 bot 侧承担「编排 + 预览模拟」等能力，admin 仍需要少量 bot 能力才能工作
//! （菜单预览、模拟消息、bot 资料推送、子 Bot 绑定、广告投递）。
//!
//! 为把这条反向依赖**收成唯一、显式、可测试的接口面**：
//! - admin 只允许 `use sousou_bot::admin_api::*` 这一条路径（由 C-1b 源码级守卫测试锁定）；
//! - 本模块逐个列出允许 admin 使用的符号，**不新增第二个入口**；
//! - 新增/删除要改这里 + 改 `docs/backend-layering-contract.md` §4.10。
//!
//! 后续若某个符号能下沉 core（例如纯函数），就从这里删掉并改 admin 引用
//! （G-1 白名单 `KNOWN_VIOLATIONS` 的 `admin → bot` 边只有当本文件为空时才能删）。

// --- 命令目录（§13.3 左列：代码注册表的只读投影）---
pub use crate::handlers::flow_catalog::command_catalog;

// --- 菜单编排 / 预览（bot 的编排器与预览模拟）---
pub use crate::compose::registry as action_registry;
pub use crate::features::catalog as feature_catalog;
pub use crate::handlers::preview_action_outcome;
pub use crate::handlers::preview_bot_command_step;
pub use crate::handlers::preview_bot_menu_root;
pub use crate::handlers::simulate_bot_message;
pub use crate::handlers::simulate_bot_search_callback;
pub use crate::handlers::PreviewRequest;
pub use crate::handlers::INPUT_FIELD_PLACEHOLDER;

// --- 模板校验（依赖 bot 的 features::variables）---
pub use crate::body_vars::validate_page_template;

// --- Bot 资料 / 子 Bot 绑定 / 管理模式 ---
pub use crate::managed_bots::enable_management_mode;
pub use crate::profile::push_to_token;
pub use crate::sub_bot::{bind_bot_instance, BindBotError, BindScope};

// --- 广告投递（Telegram 发送，属 bot 接入层职责）---
pub use crate::ads_delivery::deliver_ad_message;
