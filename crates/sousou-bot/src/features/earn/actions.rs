//! Earn actions: read-only link projections and promotion reward claims.

use std::collections::BTreeMap;

use chrono::Utc;
use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract, ActionOutputField,
    ActionOutputKind, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::*;

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};
use crate::view_support::{official_channel_username, pct_encode};

pub const SHARE_LINKS_QUERY_ID: &str = "earn.share_links.query";
pub const OFFICIAL_CHANNEL_QUERY_ID: &str = "earn.official_channel.query";
pub const BADGE_CLAIM_ID: &str = "earn.badge.claim";
pub const BIO_CLAIM_ID: &str = "earn.bio.claim";
pub const FOLLOW_CLAIM_ID: &str = "earn.follow.claim";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(share_links_query_def(), share_links_query);
    registry.register(official_channel_query_def(), official_channel_query);
    registry.register(claim_def(BADGE_CLAIM_ID, "领取昵称奖励"), claim_badge);
    registry.register(claim_def(BIO_CLAIM_ID, "领取简介奖励"), claim_bio);
    registry.register(claim_def(FOLLOW_CLAIM_ID, "领取关注奖励"), claim_follow);
}

fn share_links_query_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(SHARE_LINKS_QUERY_ID),
        title: "查询邀请分享链接".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField { key: "label".into(), label: "文案".into(), kind: ValueKind::Text },
                ActionOutputField { key: "url".into(), label: "链接".into(), kind: ValueKind::Text },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn official_channel_query_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(OFFICIAL_CHANNEL_QUERY_ID),
        title: "查询官方频道链接".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField { key: "url".into(), label: "链接".into(), kind: ValueKind::Text },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn claim_def(id: &str, title: &str) -> ActionDef {
    ActionDef {
        id: ActionId::new(id),
        title: title.into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn share_links_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let link = crate::links::referral_link(&*env.ctx, env.uid).await;
        let text = env.ctx.brand().share_text();
        let tg = format!(
            "https://t.me/share/url?url={}&text={}",
            pct_encode(&link),
            pct_encode(&text)
        );
        let x = format!(
            "https://twitter.com/intent/tweet?url={}&text={}",
            pct_encode(&link),
            pct_encode(&text)
        );
        let rows = vec![
            BTreeMap::from([
                ("label".to_string(), Value::from("📨 电报分享 ↗")),
                ("url".to_string(), Value::from(tg)),
            ]),
            BTreeMap::from([
                ("label".to_string(), Value::from("𝕏 分享到 X ↗")),
                ("url".to_string(), Value::from(x)),
            ]),
        ];
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

fn official_channel_query<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let channel = official_channel_username(&*env.ctx);
        if channel.is_empty() {
            return ActionOutcome::Data { rows: Vec::new(), next_inputs: None };
        }
        let Some(url) = url::Url::parse(&format!("https://t.me/{channel}")).ok().map(|u| u.to_string()) else {
            return ActionOutcome::Data { rows: Vec::new(), next_inputs: None };
        };
        ActionOutcome::Data {
            rows: vec![BTreeMap::from([("url".to_string(), Value::from(url))])],
            next_inputs: None,
        }
    })
}

fn claim_badge<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move { ActionOutcome::Toast { text: claim_reward(env, "badge").await } })
}

fn claim_bio<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move { ActionOutcome::Toast { text: claim_reward(env, "bio").await } })
}

fn claim_follow<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move { ActionOutcome::Toast { text: claim_reward(env, "follow").await } })
}

async fn claim_reward(env: &ActionEnv<'_>, kind: &str) -> String {
    let rules = load_rules(env.ctx.engine().storage.as_ref()).await.unwrap_or_default();
    let task_enabled = match kind {
        "badge" => rules.promo.enabled && rules.promo.badge_enabled,
        "bio" => rules.promo.enabled && rules.promo.bio_enabled,
        "follow" => rules.follow_channel.enabled,
        _ => return "未知奖励类型。".to_string(),
    };
    if !task_enabled {
        return match kind {
            "follow" => "关注官方频道奖励当前未开启。".to_string(),
            _ => "推广奖励当前未开启。".to_string(),
        };
    }
    let eligible = match kind {
        "badge" => {
            let Some(name) = env.reward.user_display_name(env.uid).await else {
                return "无法读取 Telegram 资料，请稍后重试。".to_string();
            };
            let lower = name.to_lowercase();
            lower.contains(&env.ctx.brand().name.to_lowercase())
                || lower.contains(&env.ctx.brand().latin.to_lowercase())
        }
        "bio" => {
            let Some(bio) = env.reward.user_bio(env.uid).await else {
                return "无法读取 Telegram 资料，请稍后重试。".to_string();
            };
            let lower = bio.to_lowercase();
            lower.contains("t.me/")
                || lower.contains(&env.ctx.brand().name.to_lowercase())
                || lower.contains(&env.ctx.brand().latin.to_lowercase())
        }
        "follow" => {
            let name = official_channel_username(&*env.ctx);
            if name.is_empty() {
                return "尚未配置官方频道，请联系管理员。".to_string();
            }
            match env.reward.channel_member(&name, env.uid).await {
                Some(v) => v,
                None => return "无法确认关注状态，请先关注官方频道后再试。".to_string(),
            }
        }
        _ => return "未知奖励类型。".to_string(),
    };
    if !eligible {
        return match kind {
            "badge" => format!("暂未满足领取条件：请先把昵称加入「{}」后再领取。", env.ctx.brand().name),
            "bio" => "暂未满足领取条件：请先把邀请链接挂到个人简介后再领取。".to_string(),
            "follow" => "暂未满足领取条件：请先关注官方频道后再领取。".to_string(),
            _ => "暂未满足领取条件。".to_string(),
        };
    }
    let prior = env
        .ctx
        .engine()
        .storage
        .count_earning_events(env.uid, TX_KIND_PROMO_REWARD, kind)
        .await
        .unwrap_or(0);
    let rand = Utc::now().timestamp_subsec_nanos();
    let Some(cents) = promo_reward_cents(&rules, kind, prior, rand) else {
        return "当前奖励金额未配置。".to_string();
    };
    if env.preview() {
        return format!("预览：符合条件，将发放 {:.2} USDT（未入账）。", cents as f64 / 100.0);
    }
    let now = Utc::now();
    let day = beijing_day(now);
    let tx_id = format!("promo:{uid}:{kind}:{}", day_str(day), uid = env.uid);
    let memo = match kind {
        "badge" => "昵称推广奖励",
        "bio" => "简介推广奖励",
        "follow" => "关注官方频道奖励",
        _ => "推广奖励",
    };
    let req = EarningCreditRequest {
        beneficiary_uid: env.uid,
        amount_cents: cents,
        tx_kind: TX_KIND_PROMO_REWARD.to_string(),
        tx_id,
        memo: memo.to_string(),
        source_ref: kind.to_string(),
        earning_day: Some(day),
        user_daily_cap_cents: None,
        user_lifetime_cap_cents: None,
        global_daily_cap_cents: None,
    };
    match env.ctx.engine().storage.credit_earning(&req).await {
        Ok(EarningCreditOutcome::Credited) => {
            format!("✅ 已领取 {:.2} USDT，已计入联盟余额。", cents as f64 / 100.0)
        }
        Ok(EarningCreditOutcome::Duplicate) => "今日已领取，明天再来。".to_string(),
        Ok(EarningCreditOutcome::Capped) => "今日奖励额度已用完。".to_string(),
        Err(e) => format!("发放失败：{e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::RewardCheckPort;
    use crate::features::test_support::{test_ctx, NoReward};

    struct EligibleReward;
    #[async_trait::async_trait]
    impl RewardCheckPort for EligibleReward {
        async fn user_display_name(&self, _uid: i64) -> Option<String> { Some("搜搜 Fan".into()) }
        async fn user_bio(&self, _uid: i64) -> Option<String> { Some("t.me/example".into()) }
        async fn channel_member(&self, _channel: &str, _uid: i64) -> Option<bool> { Some(true) }
    }

    fn env<'a>(ctx: &'a crate::handlers::BotRuntimeContext, reward: &'a dyn RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv { ctx, uid: 42, display_name: "tester", chat_id: Some(42), in_private_chat: true, page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward, channel_ops: None }
    }

    #[tokio::test]
    async fn share_and_official_link_queries_return_data_rows() {
        let (ctx, _) = test_ctx(false).await;
        let reward = NoReward;
        let environment = env(&ctx, &reward);
        let registry = crate::actions::registry();
        let out = registry.execute(SHARE_LINKS_QUERY_ID, &environment, ActionInput::empty()).await;
        let ActionOutcome::Data { rows, .. } = out else { panic!("expected data, got {out:?}"); };
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.contains_key("label") && r.contains_key("url")));
        let out = registry.execute(OFFICIAL_CHANNEL_QUERY_ID, &environment, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Data { .. }));
    }

    #[tokio::test]
    async fn claim_checks_eligibility_and_preview_never_credits() {
        let mut rules = sousou_core::EarningRules::default();
        rules.promo.enabled = true;
        rules.promo.badge_enabled = true;
        rules.promo.first_cents = 500;
        rules.promo.daily_min_cents = 500;
        rules.promo.daily_max_cents = 500;

        let (preview_ctx, _) = test_ctx(true).await;
        let reward = EligibleReward;
        preview_ctx.engine.storage.put_setting("earning_rules", &serde_json::to_value(&rules).unwrap()).await.unwrap();
        let preview_env = env(&preview_ctx, &reward);
        let out = crate::actions::registry().execute(BADGE_CLAIM_ID, &preview_env, ActionInput::empty()).await;
        let ActionOutcome::Toast { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("预览"), "{text}");
        let totals = preview_ctx.engine.storage.list_wallet_transactions(Some(42), 10).await.unwrap();
        assert!(totals.is_empty());

        let (real_ctx, _) = test_ctx(false).await;
        real_ctx.engine.storage.put_setting("earning_rules", &serde_json::to_value(&rules).unwrap()).await.unwrap();
        let real_env = env(&real_ctx, &reward);
        let out = crate::actions::registry().execute(BADGE_CLAIM_ID, &real_env, ActionInput::empty()).await;
        let ActionOutcome::Toast { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("已领取") || text.contains("暂未"), "{text}");
    }
}
