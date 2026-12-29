//! 命令注册表（新模型「命令是主体」）。
//!
//! 唯一的命令表在 `registry.rs`（26 条旧命令 + `/withdraw` + `/clone`），
//! 每条命令一个目录（`help/` `report/` `ads_order/` `group_moderation/` …）。
//!
//! 旧的「一张 `entrypoints()` 表 + `CommandScope` + `find_for_scope` + 页面/动作目标」
//! 已按 §11 步骤 6 删除：命令分发唯一走 `flows`（`flow_runtime::try_handle_command`）。

pub mod ads_order;
pub mod bot_misc;
pub mod bot_pages;
pub mod clone;
pub mod group_member;
pub mod group_moderation;
pub mod help;
pub mod registry;
pub mod report;
pub mod withdraw;

/// 群里这条消息是不是「群搜索命令」（`/s` `/so` `/search`）。
///
/// 走新引擎的别名解析（`EntryScope::Group` + `name` 或 alias → `search`）。
pub(crate) fn is_group_search_command(text: &str) -> bool {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('/') {
        return false;
    }
    let head = trimmed.split_whitespace().next().unwrap_or("");
    let name = head
        .split('@')
        .next()
        .unwrap_or("")
        .trim_start_matches('/')
        .to_ascii_lowercase();
    if name.is_empty() {
        return false;
    }
    let Ok(engine) = registry::engine() else { return false };
    engine
        .resolve_in_scope(sousou_core::flow::EntryScope::Group, &name)
        .is_some_and(|c| c.name == "search")
}
