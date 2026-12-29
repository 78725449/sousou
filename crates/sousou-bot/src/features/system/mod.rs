//! System-level actions that operate on generic runtime state.
//!
//! 也收通用 runtime 状态的写入口（§4.7 A-4）：handlers 写库只经 features。

use sousou_core::action::{
    ActionBindingMode,ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract};
use sousou_core::ids::ActionId;
use sousou_core::traits::StorageRepository;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

pub const CANCEL_INPUT_ID: &str = "system.cancel_input";
pub const VIEW_REFRESH_ID: &str = "view.refresh";

/// 写用户展示资料（昵称 / @username）（唯一写入口；handlers 不直接调 `storage`，§4.7 A-4）。
///
/// 写库失败静默忽略（与迁移前 `let _ = storage.upsert_user_profile(..)` 一致）。
pub async fn upsert_user_profile(storage: &dyn StorageRepository, profile: &sousou_core::TgUserProfile) {
    let _ = storage.upsert_user_profile(profile).await;
}

/// 设文档 reaction 绝对总数（唯一写入口；handlers 不直接调 `storage`，§4.7 A-4）。
pub async fn set_document_reactions(storage: &dyn StorageRepository, doc_id: &str, total: i32) {
    let _ = storage.set_document_reactions(doc_id, total).await;
}

/// 累加文档 reaction 增量（唯一写入口；handlers 不直接调 `storage`，§4.7 A-4）。
pub async fn add_document_reactions(storage: &dyn StorageRepository, doc_id: &str, delta: i32) {
    let _ = storage.add_document_reactions(doc_id, delta).await;
}

pub fn register(registry: &mut ActionRegistry) {
    registry.register(cancel_input_def(), cancel_input);
    registry.register(view_refresh_def(), view_refresh);
}

fn cancel_input_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(CANCEL_INPUT_ID),
        title: "取消当前输入".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Internal,
    }
}

/// `/cancel`：取消当前 `(user_id, chat_id)` 的 active flow 会话（§13.2）。
///
/// 旧模型里这里清的是 `PendingActionSessions`（内存态 + KV 镜像）；新模型
/// 会话只在 `session` 表（`FlowSessionStore`），取消 = 把 active 置 `cancelled`。
fn cancel_input<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        if env.preview() {
            return ActionOutcome::Ack;
        }
        let Some(chat_id) = env.chat_id else {
            return ActionOutcome::Text("当前没有待取消的输入。".into());
        };
        match env
            .ctx
            .storage()
            .cancel_active_flow_sessions(env.uid, chat_id)
            .await
        {
            Ok(()) => ActionOutcome::Notice { text: "已取消当前输入。".into() },
            Err(e) => {
                tracing::warn!("cancel flow session failed: {e}");
                ActionOutcome::Notice { text: "⚠️ 取消失败，请稍后重试。".into() }
            }
        }
    })
}

fn view_refresh_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(VIEW_REFRESH_ID), title: "刷新当前页".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn view_refresh<'a>(_env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        ActionOutcome::Refresh { scope: crate::actions::RefreshScope::Body, inputs: std::collections::BTreeMap::new(), text: None }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_action_def_is_valid() {
        let def = cancel_input_def();
        assert!(def.validate().is_empty());
        assert_eq!(def.id.as_str(), CANCEL_INPUT_ID);
    }
}
