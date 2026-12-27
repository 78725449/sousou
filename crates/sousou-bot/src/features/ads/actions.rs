//! Atomic ad actions. Handlers own validation and data access; Telegram
//! delivery and session storage remain in `handlers/action_runtime.rs`.

use sousou_core::action::{ActionInputField, InputSource, ValueKind};

use crate::actions::ActionRegistry;

use super::ads_keywords::{
    keyword_buy, keyword_buy_def, keyword_expiring_query, keyword_expiring_query_def,
    keyword_hot_query, keyword_hot_query_def, keyword_quote, keyword_quote_def,
    keyword_reminder_set, keyword_reminder_set_def, keyword_view, keyword_view_def,
};
use super::ads_orders::{
    order_create, order_create_def, order_create_input, order_edit, order_edit_def, order_edit_input,
    order_pay, order_pay_def, order_recharge, order_recharge_def, order_view, order_view_def,
};
use super::ads_slots::{slots_query, slots_query_def};

pub const SLOTS_QUERY_ID: &str = "ads.slots.query";
pub const ORDER_CREATE_ID: &str = "ads.order.create";
pub const ORDER_EDIT_ID: &str = "ads.order.edit_creative";
pub const ORDER_VIEW_ID: &str = "ads.order.view";
pub const ORDER_PAY_ID: &str = "ads.order.pay";
pub const ORDER_RECHARGE_ID: &str = "ads.order.recharge";
pub const KEYWORD_HOT_QUERY_ID: &str = "ads.keyword.hot.query";
pub const KEYWORD_EXPIRING_QUERY_ID: &str = "ads.keyword.expiring.query";
pub const KEYWORD_VIEW_ID: &str = "ads.keyword.view";
pub const KEYWORD_QUOTE_ID: &str = "ads.keyword.quote";
pub const KEYWORD_BUY_ID: &str = "ads.keyword.buy";
pub const KEYWORD_REMINDER_SET_ID: &str = "ads.keyword.reminder.set";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(slots_query_def(), slots_query);
    registry.register_with_input(order_create_def(), order_create, Some(order_create_input));
    registry.register_with_input(order_edit_def(), order_edit, Some(order_edit_input));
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

pub(super) fn number_input(key: &str, label: &str, required: bool, sources: &[InputSource]) -> ActionInputField {
    ActionInputField {
        key: key.into(), label: label.into(), kind: ValueKind::Number, required,
        allowed_sources: sources.to_vec(),
    }
}

pub(super) fn text_input(key: &str, label: &str, required: bool, sources: &[InputSource]) -> ActionInputField {
    ActionInputField {
        key: key.into(), label: label.into(), kind: ValueKind::Text, required,
        allowed_sources: sources.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    async fn order_create_collects_fields_and_preview_confirm_does_not_write() {
        let (ctx, storage) = test_ctx(false).await;
        let slot = enabled_brand_slot(&storage).await;
        let reward = NoReward;
        let real_env = env(&ctx, &reward);
        let registry = crate::compose::registry();

        let out = registry
            .execute(ORDER_CREATE_ID, &real_env, ActionInput::empty().with("slot_id", slot.id))
            .await;
        let ActionOutcome::Prompt(prompt) = out else { panic!("expected prompt, got {out:?}"); };
        let mut session = prompt.session;
        for (text, expect_page) in [("测试广告", false), ("https://example.com", false), ("测试", false), ("1", true)] {
            let out = registry.handle_input(&real_env, &mut session, text).await;
            if expect_page {
                let ActionOutcome::Page(page) = out else { panic!("expected confirm page, got {out:?}"); };
                assert!(page.text().contains("请确认广告订单"));
            } else {
                let ActionOutcome::Prompt(next) = out else { panic!("expected prompt for {text}, got {out:?}"); };
                session = next.session;
            }
        }
        assert!(storage.list_ad_orders(None, Some(42), 10).await.unwrap().is_empty());

        let mut preview_ctx = ctx.clone();
        preview_ctx.preview = true;
        let preview_env = env(&preview_ctx, &reward);
        let out = registry
            .execute(ORDER_CREATE_ID, &preview_env, ActionInput::empty().with("confirm", true))
            .await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
        assert!(storage.list_ad_orders(None, Some(42), 10).await.unwrap().is_empty());

        let out = registry
            .execute(ORDER_CREATE_ID, &real_env, ActionInput::empty().with("confirm", true))
            .await;
        assert!(matches!(out, ActionOutcome::Page(_)), "{out:?}");
        let orders = storage.list_ad_orders(None, Some(42), 10).await.unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].slot_id, slot.id);
        assert_eq!(orders[0].title, "测试广告");
    }

    #[tokio::test]
    async fn order_edit_collects_new_creative_and_saves_on_confirm() {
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
            .execute(ORDER_EDIT_ID, &environment, ActionInput::empty().with("order_id", order.id))
            .await;
        let ActionOutcome::Prompt(prompt) = out else { panic!("expected edit prompt, got {out:?}"); };
        let mut session = prompt.session;
        let out = registry.handle_input(&environment, &mut session, "新标题").await;
        let ActionOutcome::Prompt(next) = out else { panic!("expected url prompt, got {out:?}"); };
        session = next.session;
        let out = registry.handle_input(&environment, &mut session, "https://new.example").await;
        let ActionOutcome::Page(page) = out else { panic!("expected edit confirm page, got {out:?}"); };
        assert!(page.text().contains("确认修改广告创意"));
        let out = registry
            .execute(
                ORDER_EDIT_ID,
                &environment,
                ActionInput::empty().with("order_id", order.id).with("confirm", true),
            )
            .await;
        assert!(matches!(out, ActionOutcome::Page(_)), "{out:?}");
        let updated = storage.get_ad_order(order.id).await.unwrap().unwrap();
        assert_eq!(updated.title, "新标题");
        assert_eq!(updated.target_url, "https://new.example");
    }

}
