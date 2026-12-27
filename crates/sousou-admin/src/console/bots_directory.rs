//! BOT 目录与归属：用户名归一化、主 / 系统 BOT 判定、菜单列解析快照、归属校验。
//!
//! 只回答「这个 BOT 是谁的、叫什么、挂在哪个菜单」；JSON 投影在 `bots_view.rs`。

use super::ApiError;
use axum::http::StatusCode;
use serde::Deserialize;
use sousou_core::*;
use crate::AdminState;

pub(super) async fn owned_sub_bot(
    st: &AdminState,
    username: &str,
    owner_uid: Option<i64>,
) -> std::result::Result<BotInstance, ApiError> {
    let inst = st
        .engine
        .storage
        .get_bot_instance(username)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("bot @{username}")))?;
    if let Some(uid) = owner_uid {
        if inst.owner_tg_uid != Some(uid) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "not your bot"));
        }
    }
    Ok(inst)
}

#[derive(Deserialize, Default)]
pub(super) struct BotInstancesQuery {
    pub channel: Option<String>,
    pub beneficiary: Option<String>,
    pub status: Option<String>,
    pub q: Option<String>,
    /// 分页：all | system | clone（系统 BOT / 克隆 BOT）。
    pub tab: Option<String>,
    /// 按来源（owner uid）过滤克隆 BOT。
    pub source: Option<String>,
}

/// `bot_username` 归一化（唯一实现在 `sousou_core::normalize_public_username`）：
/// 去空白、去 @、小写，与存储层 bindings key 一致。
pub(super) fn norm_bot(username: &str) -> String {
    normalize_public_username(username)
}

/// 主 BOT = env 第一个 BOT（§9.3，小写去 @）。
pub(super) fn main_bot_username(st: &AdminState) -> String {
    st.config
        .bot_endpoints
        .first()
        .map(|b| norm_bot(&b.username))
        .unwrap_or_default()
}

/// 系统 BOT 用户名集合：env `bot_endpoints` + DB 系统实例（`owner_tg_uid.is_none()`）。
pub(super) fn system_bot_names(st: &AdminState, instances: &[BotInstance]) -> std::collections::BTreeSet<String> {
    st.config
        .bot_endpoints
        .iter()
        .map(|b| norm_bot(&b.username))
        .chain(
            instances
                .iter()
                .filter(|i| i.owner_tg_uid.is_none())
                .map(|i| norm_bot(&i.bot_username)),
        )
        .filter(|u| !u.is_empty())
        .collect()
}

/// 菜单列解析快照：**同一套规则**在 `sousou_core::menu::resolve::BotMenuDirectory`，
/// 这里只做「一次加载 + 逐行纯内存查询」的后台适配（不重复实现解析链）。
pub(super) struct MenuColumns {
    directory: sousou_core::menu::BotMenuDirectory,
}

impl MenuColumns {
    pub(super) async fn load(st: &AdminState, instances: &[BotInstance]) -> Self {
        let menus = st.engine.storage.list_menus().await.unwrap_or_default();
        let bindings = st.engine.storage.list_bot_menu_bindings().await.unwrap_or_default();
        let env: Vec<String> = st.config.bot_endpoints.iter().map(|b| b.username.clone()).collect();
        Self { directory: sousou_core::menu::BotMenuDirectory::new(menus, &bindings, instances, &env) }
    }

    /// 系统 BOT 用户名集合（env + DB 系统实例）。
    pub(super) fn system_bots(&self) -> &std::collections::BTreeSet<String> {
        self.directory.system_bots()
    }

    /// (menu_id, menu_name, menu_inherited_from)，规则见契约 §9.3。
    pub(super) fn resolve(&self, _instance: Option<&BotInstance>, username: &str) -> (Option<i64>, Option<String>, Option<String>) {
        let res = self.directory.resolve(username);
        let menu_id = res.menu.as_ref().map(|m| m.id);
        let menu_name = res.menu.as_ref().map(|m| m.brand_name.clone());
        (menu_id, menu_name, res.inherited_from)
    }
}
