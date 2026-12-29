//! Atomic ad actions. Handlers own validation and data access; Telegram
//! delivery and session storage remain in `handlers/action_runtime.rs`.

use crate::actions::ActionRegistry;

use super::keywords::{
    keyword_buy, keyword_buy_def, keyword_expiring_query, keyword_expiring_query_def,
    keyword_hot_query, keyword_hot_query_def, keyword_quote, keyword_quote_def,
    keyword_reminder_set, keyword_reminder_set_def, keyword_view, keyword_view_def,
};
use super::orders::{
    order_create, order_create_def, order_edit, order_edit_def, order_pay, order_pay_def,
    order_recharge, order_recharge_def, order_view, order_view_def,
};
use super::slots::{slots_query, slots_query_def};

pub fn register(registry: &mut ActionRegistry) {
    registry.register(slots_query_def(), slots_query);
    registry.register(order_create_def(), order_create);
    registry.register(order_edit_def(), order_edit);
    registry.register(order_view_def(), order_view);
    registry.register(order_pay_def(), order_pay);
    registry.register(order_recharge_def(), order_recharge);
    registry.register(keyword_hot_query_def(), keyword_hot_query);
    registry.register(keyword_expiring_query_def(), keyword_expiring_query);
    registry.register(keyword_view_def(), keyword_view);
    registry.register(keyword_quote_def(), keyword_quote);
    registry.register(keyword_buy_def(), keyword_buy);
    registry.register(keyword_reminder_set_def(), keyword_reminder_set);
}

#[cfg(test)]
mod tests {
    use super::super::{
        KEYWORD_HOT_QUERY_ID, KEYWORD_QUOTE_ID, KEYWORD_REMINDER_SET_ID, KEYWORD_VIEW_ID,
        ORDER_CREATE_ID, ORDER_EDIT_ID, ORDER_PAY_ID, SLOTS_QUERY_ID,
    };
    use crate::actions::{ActionEnv, ActionInput, ActionOutcome};
    use sousou_core::*;
    use sousou_core::AdsSlotsStore;
    use crate::features::test_support::{test_ctx, NoReward};

    fn env<'a>(ctx: &'a crate::context::BotRuntimeContext, reward: &'a dyn crate::actions::RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }

    #[tokio::test]
    async fn slots_and_keyword_queries_return_data() {
        let (ctx, storage) = test_ctx(false).await;
        let mut slot = storage.list_ad_slots(true).await.unwrap().into_iter().next().unwrap();
        slot.enabled = true;
        storage.upsert_ad_slot(&slot).await.unwrap();
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::compose::registry();
        let out = registry.execute(SLOTS_QUERY_ID, &environment, ActionInput::empty()).await;
        let ActionOutcome::Data { rows, .. } = out else { panic!("expected slots data, got {out:?}"); };
        assert!(!rows.is_empty());
        assert!(rows[0].get("slot_id").is_some() && rows[0].get("title").is_some());
        let out = registry.execute(KEYWORD_HOT_QUERY_ID, &environment, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Data { .. }));
        let out = registry.execute(KEYWORD_VIEW_ID, &environment, ActionInput::empty().with("keyword", "测试")).await;
        assert!(matches!(out, ActionOutcome::Page(_)));
    }

    #[tokio::test]
    async fn order_pay_preview_has_no_wallet_side_effect() {
        let (ctx, storage) = test_ctx(true).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let mut seed = storage.list_ad_slots(true).await.unwrap().into_iter().find(|s| s.kind != AD_KIND_KEYWORD_RANK).unwrap();
        seed.enabled = true;
        let slot = storage.upsert_ad_slot(&seed).await.unwrap();
        let draft = AdOrderDraft {
            slot_id: slot.id,
            title: "测试广告".into(),
            target_url: "https://example.com".into(),
            keyword: "测试".into(),
            match_mode: "broad".into(),
            ..Default::default()
        };
        let order = storage.create_ad_order(42, &draft).await.unwrap();
        let before = storage.get_ad_order(order.id).await.unwrap().unwrap();
        let out = crate::compose::registry().execute(ORDER_PAY_ID, &environment, ActionInput::empty().with("order_id", order.id)).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
        let after = storage.get_ad_order(order.id).await.unwrap().unwrap();
        assert_eq!(before.status, after.status);
    }

    #[tokio::test]
    async fn keyword_quote_and_reminder_preview_are_side_effect_free() {
        let (ctx, storage) = test_ctx(true).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let out = crate::compose::registry().execute(KEYWORD_QUOTE_ID, &environment, ActionInput::empty().with("keyword", "测试").with("rank", 1_i64)).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
        assert!(storage.list_ad_orders(None, Some(42), 10).await.unwrap().is_empty());
        let out = crate::compose::registry().execute(KEYWORD_REMINDER_SET_ID, &environment, ActionInput::empty().with("keyword", "测试").with("rank", 1_i64).with("enabled", true)).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
    }
    async fn enabled_brand_slot(storage: &sousou_storage::MemoryStorage) -> AdSlot {
        let mut slot = storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_BRAND_CERT)
            .unwrap();
        slot.enabled = true;
        storage.upsert_ad_slot(&slot).await.unwrap()
    }

    #[tokio::test]
    async fn order_create_takes_flow_inputs_and_preview_does_not_write() {
        let (ctx, storage) = test_ctx(false).await;
        let slot = enabled_brand_slot(&storage).await;
        let reward = NoReward;
        let real_env = env(&ctx, &reward);
        let registry = crate::compose::registry();

        // 缺 title → 校验失败（不再 Prompt 一步步问）
        let out = registry
            .execute(ORDER_CREATE_ID, &real_env, ActionInput::empty().with("slot_id", slot.id))
            .await;
        let ActionOutcome::Toast { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("广告标题"), "{text}");

        // flow 的 7 步把值一次性送来 → 直接建单
        let full = ActionInput::empty()
            .with("slot_id", slot.id)
            .with("title", "测试广告")
            .with("url", "https://example.com")
            .with("keyword", "测试")
            .with("match_mode", "broad")
            .with("target_chat", "@chan")
            .with("content", "文案");
        let out = registry.execute(ORDER_CREATE_ID, &real_env, full.clone()).await;
        let ActionOutcome::Page(page) = out else { panic!("expected order page, got {out:?}"); };
        assert!(page.text().contains("测试广告") || page.text().contains("订单"), "{}", page.text());
        let orders = storage.list_ad_orders(None, Some(42), 10).await.unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].slot_id, slot.id);
        assert_eq!(orders[0].title, "测试广告");

        // 预览不写库
        let mut preview_ctx = ctx.clone();
        preview_ctx.preview = true;
        let preview_env = env(&preview_ctx, &reward);
        let out = registry.execute(ORDER_CREATE_ID, &preview_env, full).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }), "{out:?}");
        assert_eq!(storage.list_ad_orders(None, Some(42), 10).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn order_edit_takes_flow_inputs_and_saves_creative() {
        let (ctx, storage) = test_ctx(false).await;
        let slot = enabled_brand_slot(&storage).await;
        let draft = AdOrderDraft {
            slot_id: slot.id,
            title: "旧标题".into(),
            target_url: "https://old.example".into(),
            keyword: "旧词".into(),
            match_mode: "broad".into(),
            ..Default::default()
        };
        let order = storage.create_ad_order(42, &draft).await.unwrap();
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::compose::registry();

        let out = registry
            .execute(
                ORDER_EDIT_ID,
                &environment,
                ActionInput::empty()
                    .with("order_id", order.id)
                    .with("title", "新标题")
                    .with("url", "https://new.example"),
            )
            .await;
        assert!(matches!(out, ActionOutcome::Page(_)), "{out:?}");
        let updated = storage.get_ad_order(order.id).await.unwrap().unwrap();
        assert_eq!(updated.title, "新标题");
        assert_eq!(updated.target_url, "https://new.example");
    }
}
