//! BOT 管理与克隆 BOT 模块：系统 BOT、克隆 BOT 分页/增长、MiniApp 我的机器人。
//! 从 console.rs 按 BOT 用例纵切，路由仍由 console::console_routes 统一挂载。
//!
//! 本文件只做「门面」：对外暴露的子模块与 re-export，实现按用例切成四块——
//! - [`bots_view`]：BOT 的 API 形状（请求体、JSON 行投影、菜单列写入）；
//! - [`bots_directory`]：用户名归一化、主 / 系统 BOT 判定、菜单列解析快照、归属校验；
//! - [`bots_instances`]：BOT 实例列表/绑定/改名/启停/删除/增长；
//! - [`bots_profile`]：Bot 资料配置、子 BOT 名称校验与 Telegram 资料下发、菜单绑定。
//!
//! MiniApp 的「我的机器人」四个端点在 `webapp.rs`（与其它 MiniApp 端点同一处）。

// ---- 后台路由（console/mod.rs 里 `use bots::{...}`） ----

pub(super) use super::bots_instances::{
    admin_bind_bot_instance, admin_bot_instance_growth, admin_delete_bot_instance,
    admin_list_bot_instances, admin_list_cloned_bots, admin_rename_bot_instance,
    admin_set_bot_instance_active,
};
pub(super) use super::bots_profile::{
    admin_bind_bot_menu, admin_get_bot_profile, admin_set_bot_profile,
    admin_sync_bot_instance_profile,
};
