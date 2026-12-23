use serde_json::Value;
use sousou_core::*;

use crate::handlers::BotRuntimeContext;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuMode {
    Draft,
    Published,
}

#[derive(Debug, Clone)]
pub struct EffectiveMenu {
    pub owner_system_bot: String,
    pub revision: Option<i32>,
    pub doc: MenuDoc,
    pub is_fallback: bool,
}

fn parse_doc(value: Option<&Value>) -> Option<MenuDoc> {
    let v = value?;
    if !v.is_object() || v.as_object().is_some_and(|m| m.is_empty()) {
        return None;
    }
    serde_json::from_value::<MenuDoc>(v.clone()).ok()
}

async fn main_system_bot(ctx: &BotRuntimeContext) -> String {
    if let Some(first) = ctx
        .env_bot_usernames
        .iter()
        .map(|u| u.trim().trim_start_matches('@'))
        .find(|u| !u.is_empty())
    {
        return first.to_ascii_lowercase();
    }
    if let Ok(system_bots) = ctx.engine.storage.list_system_bots().await {
        if let Some(first) = system_bots.first() {
            return first.bot_username.to_ascii_lowercase();
        }
    }
    ctx.endpoint
        .username
        .trim()
        .trim_start_matches('@')
        .to_ascii_lowercase()
}

async fn is_system_bot(ctx: &BotRuntimeContext, username: &str) -> bool {
    let key = username.trim().trim_start_matches('@').to_ascii_lowercase();
    if key.is_empty() {
        return false;
    }
    if ctx
        .env_bot_usernames
        .iter()
        .any(|u| u.trim().trim_start_matches('@').eq_ignore_ascii_case(&key))
    {
        return true;
    }
    match ctx.engine.storage.get_bot_instance(&key).await {
        Ok(Some(inst)) => inst.owner_tg_uid.is_none(),
        _ => false,
    }
}

/// Resolve the effective menu for the current bot instance.
/// System bot -> own menu; clone bot -> channel system bot; missing parent -> main system bot -> default.
pub async fn resolve_effective_menu(ctx: &BotRuntimeContext, mode: MenuMode) -> EffectiveMenu {
    let self_username = ctx
        .endpoint
        .username
        .trim()
        .trim_start_matches('@')
        .to_ascii_lowercase();
    let main = main_system_bot(ctx).await;
    let owner = if ctx.owner_tg_uid.is_none() {
        self_username.clone()
    } else {
        let parent = ctx
            .engine
            .storage
            .get_bot_instance(&self_username)
            .await
            .ok()
            .flatten()
            .and_then(|i| i.parent_bot_username);
        match parent {
            Some(p) if is_system_bot(ctx, &p).await => p.to_ascii_lowercase(),
            _ => main.clone(),
        }
    };

    let stored = ctx
        .engine
        .storage
        .get_bot_menu(&owner)
        .await
        .ok()
        .flatten();
    let doc_value = match (&stored, mode) {
        (Some(menu), MenuMode::Published) => menu.published_doc.as_ref(),
        (Some(menu), MenuMode::Draft) => Some(&menu.draft_doc),
        (None, _) => None,
    };
    let revision = stored.as_ref().and_then(|m| m.published_revision_no);
    if let Some(doc) = parse_doc(doc_value) {
        return EffectiveMenu {
            owner_system_bot: owner,
            revision,
            doc,
            is_fallback: false,
        };
    }

    // Fallback order: published -> main system bot -> default.
    if mode == MenuMode::Draft {
        if let Ok(Some(menu)) = ctx.engine.storage.get_bot_menu(&owner).await {
            if let Some(doc) = parse_doc(menu.published_doc.as_ref()) {
                return EffectiveMenu {
                    owner_system_bot: owner,
                    revision: menu.published_revision_no,
                    doc,
                    is_fallback: false,
                };
            }
        }
    }
    if owner != main {
        if let Ok(Some(menu)) = ctx.engine.storage.get_bot_menu(&main).await {
            let v = match mode {
                MenuMode::Draft => Some(&menu.draft_doc),
                MenuMode::Published => menu.published_doc.as_ref(),
            };
            if let Some(doc) = parse_doc(v) {
                return EffectiveMenu {
                    owner_system_bot: main,
                    revision: menu.published_revision_no,
                    doc,
                    is_fallback: true,
                };
            }
        }
    }
    EffectiveMenu {
        owner_system_bot: owner,
        revision: None,
        doc: crate::menu::defaults::default_menu_doc(),
        is_fallback: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brand::Brand;
    use crate::handlers::BotRuntimeContext;
    use crate::input::PendingInputs;
    use dashmap::DashMap;
    use sousou_index::SearchEngine;
    use sousou_storage::MemoryStorage;
    use std::sync::Arc;

    fn test_ctx(engine: Arc<SearchEngine>, username: &str, owner: Option<i64>, env: Vec<&str>) -> BotRuntimeContext {
        BotRuntimeContext {
            endpoint: BotEndpointConfig {
                token: "t".into(),
                username: username.into(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
            },
            engine,
            group_prefixes: vec![],
            public_base_url: None,
            withdraw_min_cents: 0,
            payment: None,
            inputs: Arc::new(PendingInputs::new()),
            group_card_seen: Arc::new(DashMap::new()),
            bot_id: 0,
            brand: Brand::default(),
            owner_tg_uid: owner,
            env_bot_usernames: env.into_iter().map(str::to_string).collect(),
            preview: false,
        }
    }

    fn clone_instance(name: &str, owner: i64, parent: Option<&str>) -> BotInstance {
        let now = chrono::Utc::now();
        BotInstance {
            bot_username: name.into(),
            bot_id: Some(1),
            owner_tg_uid: Some(owner),
            bot_name: "Clone".into(),
            token_cipher: "v1:x".into(),
            token_masked: "1:***".into(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
            parent_bot_username: parent.map(str::to_string),
            is_active: true,
            profile_aligned: true,
            profile_drift: vec![],
            revenue_enabled: true,
            last_profile_check_at: None,
            last_seen_at: None,
            total_queries: 0,
            created_at: now,
            updated_at: now,
        }
    }

    #[tokio::test]
    async fn clone_follows_parent_system_bot_and_falls_back_to_main() {
        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        for (bot, label) in [("sys_a", "A"), ("sys_b", "B")] {
            let mut doc = crate::menu::defaults::default_menu_doc();
            doc.nodes.iter_mut().find(|n| n.node_key == "rhot").unwrap().label = label.into();
            let v = serde_json::to_value(&doc).unwrap();
            storage.save_bot_menu_draft(bot, &v, None).await.unwrap();
            storage.publish_bot_menu(bot, &v, None, "test").await.unwrap();
        }
        storage.upsert_bot_instance(&clone_instance("clone_b", 42, Some("sys_b"))).await.unwrap();
        storage.upsert_bot_instance(&clone_instance("clone_none", 43, None)).await.unwrap();

        let clone_b = test_ctx(engine.clone(), "clone_b", Some(42), vec!["sys_a", "sys_b"]);
        let effective = resolve_effective_menu(&clone_b, MenuMode::Published).await;
        assert_eq!(effective.owner_system_bot, "sys_b");
        let page = crate::menu::start_page(&clone_b).await;
        assert!(page.rows[0][0].text.ends_with('B'), "{}", page.rows[0][0].text);

        let clone_none = test_ctx(engine.clone(), "clone_none", Some(43), vec!["sys_a", "sys_b"]);
        let fallback = resolve_effective_menu(&clone_none, MenuMode::Published).await;
        assert_eq!(fallback.owner_system_bot, "sys_a");
        let page = crate::menu::start_page(&clone_none).await;
        assert!(page.rows[0][0].text.ends_with('A'), "{}", page.rows[0][0].text);
    }
}
