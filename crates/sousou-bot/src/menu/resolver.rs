//! Resolve the effective v5 MenuDoc for a BOT instance.
//! System bot -> own menu; clone bot -> its system parent; fallback -> main system bot.
//! No menu is synthesized in code.

use serde_json::Value;
use sousou_core::menu::contract::MenuDoc;

use crate::handlers::BotRuntimeContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuMode { Draft, Published }

#[derive(Debug, Clone)]
pub struct EffectiveMenu {
    pub owner_system_bot: String,
    pub revision: Option<i32>,
    pub doc: MenuDoc,
    pub is_fallback: bool,
}

fn parse_doc(value: Option<&Value>) -> Option<MenuDoc> {
    let v = value?;
    if !v.is_object() || v.as_object().is_some_and(|m| m.is_empty()) { return None; }
    if v.get("schema_version").and_then(Value::as_u64) != Some(5) { return None; }
    serde_json::from_value::<MenuDoc>(v.clone()).ok()
}

async fn main_system_bot(ctx: &BotRuntimeContext) -> String {
    if let Some(first) = ctx.env_bot_usernames.iter().map(|u| u.trim().trim_start_matches('@')).find(|u| !u.is_empty()) {
        return first.to_ascii_lowercase();
    }
    if let Ok(system_bots) = ctx.engine.storage.list_system_bots().await {
        if let Some(first) = system_bots.first() {
            return first.bot_username.to_ascii_lowercase();
        }
    }
    ctx.endpoint.username.trim().trim_start_matches('@').to_ascii_lowercase()
}

async fn is_system_bot(ctx: &BotRuntimeContext, username: &str) -> bool {
    let key = username.trim().trim_start_matches('@').to_ascii_lowercase();
    if key.is_empty() { return false; }
    if ctx.env_bot_usernames.iter().any(|u| u.trim().trim_start_matches('@').eq_ignore_ascii_case(&key)) { return true; }
    match ctx.engine.storage.get_bot_instance(&key).await {
        Ok(Some(inst)) => inst.owner_tg_uid.is_none(),
        _ => false,
    }
}

pub async fn resolve_effective_menu(ctx: &BotRuntimeContext, mode: MenuMode) -> EffectiveMenu {
    let self_username = ctx.endpoint.username.trim().trim_start_matches('@').to_ascii_lowercase();
    let main = main_system_bot(ctx).await;
    let owner = if ctx.owner_tg_uid.is_none() {
        self_username.clone()
    } else {
        let parent = ctx.engine.storage.get_bot_instance(&self_username).await.ok().flatten().and_then(|i| i.parent_bot_username);
        match parent {
            Some(p) if is_system_bot(ctx, &p).await => p.to_ascii_lowercase(),
            _ => main.clone(),
        }
    };
    let stored = ctx.engine.storage.get_bot_menu(&owner).await.ok().flatten();
    let doc_value = match (&stored, mode) {
        (Some(menu), MenuMode::Published) => menu.published_doc.as_ref(),
        (Some(menu), MenuMode::Draft) => Some(&menu.draft_doc),
        (None, _) => None,
    };
    let revision = stored.as_ref().and_then(|m| m.published_revision_no);
    if let Some(doc) = parse_doc(doc_value) {
        return EffectiveMenu { owner_system_bot: owner, revision, doc, is_fallback: false };
    }
    if mode == MenuMode::Draft {
        if let Ok(Some(menu)) = ctx.engine.storage.get_bot_menu(&owner).await {
            if let Some(doc) = parse_doc(menu.published_doc.as_ref()) {
                return EffectiveMenu { owner_system_bot: owner, revision: menu.published_revision_no, doc, is_fallback: false };
            }
        }
    }
    if owner != main {
        if let Ok(Some(menu)) = ctx.engine.storage.get_bot_menu(&main).await {
            let v = match mode { MenuMode::Draft => Some(&menu.draft_doc), MenuMode::Published => menu.published_doc.as_ref() };
            if let Some(doc) = parse_doc(v) {
                return EffectiveMenu { owner_system_bot: main, revision: menu.published_revision_no, doc, is_fallback: true };
            }
        }
    }
    EffectiveMenu { owner_system_bot: owner, revision: None, doc: MenuDoc::default(), is_fallback: true }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_v5_docs_are_accepted() {
        assert!(parse_doc(Some(&serde_json::json!({"schema_version": 4, "pages": {}, "nodes": []}))).is_none());
        assert!(parse_doc(Some(&serde_json::json!({"schema_version": 5, "pages": {}, "buttons": []}))).is_some());
    }
}
