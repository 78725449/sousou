//! Atomic wallet actions. Handlers own validation and (optional) input flows;
//! they do not render Telegram messages or mutate menu configuration.

use std::collections::BTreeMap;

use serde_json::Value;
use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract,
    ActionOutputField, ActionOutputKind, InputSource, ValueKind,
};
use sousou_core::ids::ActionId;
use sousou_core::{Result as SousouResult, SousouError};

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionRegistry};

use super::input::withdrawal_chain_for_address;

pub const RECHARGE_OPTIONS_ID: &str = "wallet.recharge.options";
pub const RECHARGE_CREATE_ORDER_ID: &str = "wallet.recharge.create_order";
pub const WITHDRAW_REQUEST_ID: &str = "wallet.withdraw.request";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(recharge_options_def(), recharge_options);
    registry.register(recharge_create_order_def(), recharge_create_order);
    registry.register(withdraw_request_def(), withdraw_request);
}

fn recharge_options_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(RECHARGE_OPTIONS_ID),
        title: "查询充值金额选项".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![
                ActionOutputField {
                    key: "amount_cents".into(),
                    label: "金额（分）".into(),
                    kind: ValueKind::Number,
                },
                ActionOutputField {
                    key: "label".into(),
                    label: "文案".into(),
                    kind: ValueKind::Text,
                },
            ],
        },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Producer,
    }
}

fn recharge_create_order_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(RECHARGE_CREATE_ORDER_ID),
        title: "创建充值订单".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![
                ActionInputField {
                    key: "amount".into(),
                    label: "金额".into(),
                    kind: ValueKind::Number,
                    required: true,
                    allowed_sources: vec![
                        InputSource::CurrentItem,
                        InputSource::Literal,
                        InputSource::UserInput,
                    ],
                },
                ActionInputField {
                    key: "method".into(),
                    label: "支付方式".into(),
                    kind: ValueKind::Select {
                        options: vec![
                            sousou_core::action::SelectOption {
                                value: "usdt".into(),
                                label: "USDT".into(),
                            },
                            sousou_core::action::SelectOption {
                                value: "okpay".into(),
                                label: "Okpay".into(),
                            },
                        ],
                    },
                    required: false,
                    allowed_sources: vec![InputSource::UserInput],
                },
            ],
        },
        output: ActionOutputContract {
            kind: ActionOutputKind::Url,
            fields: vec![],
        },
        effect: ActionEffect::Payment,
        binding_mode: ActionBindingMode::Template,
    }
}

fn withdraw_request_def() -> ActionDef {
    ActionDef {
        id: ActionId::new(WITHDRAW_REQUEST_ID),
        title: "申请提现".into(),
        description: String::new(),
        input: ActionInputSchema {
            fields: vec![
                ActionInputField {
                    key: "amount".into(),
                    label: "金额".into(),
                    kind: ValueKind::Number,
                    required: true,
                    allowed_sources: vec![InputSource::UserInput],
                },
                ActionInputField {
                    key: "address".into(),
                    label: "收款地址".into(),
                    kind: ValueKind::Text,
                    required: true,
                    allowed_sources: vec![InputSource::UserInput],
                },
            ],
        },
        output: ActionOutputContract::default(),
        effect: ActionEffect::Write,
        binding_mode: ActionBindingMode::Direct,
    }
}

fn recharge_options<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(payment) = env.ctx.payment() else {
            return ActionOutcome::Data { rows: Vec::new(), next_inputs: None };
        };
        let settings = payment.settings();
        let rows = [1000_i64, 5000, 10000]
            .into_iter()
            .filter(|cents| *cents >= settings.min_cents && *cents <= settings.max_cents)
            .map(|cents| {
                BTreeMap::from([
                    ("amount_cents".to_string(), Value::from(cents)),
                    ("label".to_string(), Value::from(format!("💳 充值 {}", cents / 100))),
                ])
            })
            .collect();
        ActionOutcome::Data { rows, next_inputs: None }
    })
}

/// flow 的 `Ask` 步把用户原文当**字符串**存（`"12.5"`）；动作的 `amount` 单位是**分**。
///
/// - 字符串 → 用户输入的 USDT 金额，`parse_recharge_amount` 解析成分（`12.5` → 1250）；
/// - 数字 → 已经是分（模板绑定 / 旧调用方传 `1250_i64`）。
fn amount_cents(input: &ActionInput) -> Option<i64> {
    match input.value("amount") {
        Some(Value::String(s)) => super::input::parse_recharge_amount(s),
        Some(v) => v.as_i64(),
        None => None,
    }
}

fn recharge_create_order<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let method = input.str("method").map(str::to_string);
        let amount = amount_cents(&input);
        create_recharge_outcome(env, amount, method).await
    })
}

/// 充值下单：`amount` / `method` 由 flow 的 `Ask` / `Choose` 步送进来
/// （旧模型这里会返回 `ActionPrompt` 让动作自收金额，新模型输入归 flow）。
async fn create_recharge_outcome(
    env: &ActionEnv<'_>,
    amount: Option<i64>,
    method: Option<String>,
) -> ActionOutcome {
        let Some(payment) = env.ctx.payment() else {
        return ActionOutcome::Notice {
            text: "⚠️ 当前实例未配置在线支付，请联系管理员手动充值。".into(),
        };
    };
    if let Some(method) = method.as_deref() {
        if method != "usdt" {
            return ActionOutcome::Notice {
                text: format!("⚠️ 当前实例暂不支持支付方式：{method}"),
            };
        }
    }
    let settings = payment.settings();
    let min_usdt = settings.min_cents as f64 / 100.0;
    let max_usdt = settings.max_cents as f64 / 100.0;
    let Some(cents) = amount else {
        return ActionOutcome::Notice {
            text: format!(
                "⚠️ 缺少充值金额：请输入数字，例如 <code>12.5</code>（范围 ${:.2} – ${:.2}）。",
                min_usdt, max_usdt
            ),
        };
    };
    if cents < settings.min_cents || cents > settings.max_cents {
        let message = format!(
            "⚠️ 单笔充值金额需在 ${:.2} – ${:.2} 之间，请重新输入或发送 /cancel 取消。",
            min_usdt, max_usdt
        );
        return ActionOutcome::Notice { text: message };
    }
    if env.preview() {
        return ActionOutcome::Notice {
            text: format!("预览：将创建充值订单（${:.2}），未产生真实支付。", cents as f64 / 100.0),
        };
    }
    match payment.create_order(env.uid, cents).await {
        Ok(order) => {
            let url = order.payment_url.clone().unwrap_or_default();
            if url.is_empty() {
                return ActionOutcome::Notice {
                    text: "⚠️ 支付渠道未返回收银台链接，请稍后重试。".into(),
                };
            }
            let expires = order
                .expires_at
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "以收银台显示为准".to_string());
            ActionOutcome::Url {
                url,
                message: Some(format!(
                    "🧾 <b>支付订单已创建</b>\n订单号：<code>{}</code>\n金额：<code>${:.2}</code>\n到期：{}\n\n支付成功后会自动记入营销余额，可在「我的」菜单查看。",
                    order.order_id,
                    order.amount_cents as f64 / 100.0,
                    expires
                )),
            }
        }
        Err(e) => ActionOutcome::Notice {
            text: format!("⚠️ 创建支付订单失败：{e}"),
        },
    }
}

fn withdraw_request<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let amount = amount_cents(&input);
        let address = input.str("address").map(str::to_string);
        withdraw_outcome(env, amount, address).await
    })
}

/// 提现下单：`amount` / `address` 由 flow 的 `Ask` 步送进来。
async fn withdraw_outcome(
    env: &ActionEnv<'_>,
    amount: Option<i64>,
    address: Option<String>,
) -> ActionOutcome {
    let min_usdt = env.ctx.withdraw_min_cents() as f64 / 100.0;
    let usage = format!(
        "💸 <b>申请提现</b>\n\n请发送：<code>金额 收款地址</code>\n例如：<code>10 T...</code>（USDT-TRC20）或 <code>10 UQ...</code>（TON）\n\n• 单笔最低 <code>${:.2}</code>\n• 提交后冻结对应收益，管理员审核通过后打款\n• 发送 /cancel 取消",
        min_usdt
    );
    let (Some(amount_cents), Some(address)) = (amount, address) else {
        return ActionOutcome::Notice { text: usage };
    };
    if address.trim().is_empty() {
        return ActionOutcome::Notice { text: usage };
    }
    if amount_cents < env.ctx.withdraw_min_cents() {
        let message = format!("⚠️ 单笔最低提现 <code>${:.2}</code>。", min_usdt);
        return ActionOutcome::Notice { text: message };
    }
    let Some(chain) = withdrawal_chain_for_address(&address) else {
        let message = "⚠️ 收款地址格式无法识别：请填写 USDT-TRC20（T 开头 34 位）或 TON 地址。".to_string();
        return ActionOutcome::Notice { text: message };
    };
    if env.preview() {
        return ActionOutcome::Notice {
            text: format!(
                "预览：提现参数已校验（${:.2} → {}），未创建提现单。",
                amount_cents as f64 / 100.0,
                chain
            ),
        };
    }
    let result: SousouResult<_> = env
        .ctx
        .storage()
        .create_withdrawal(env.uid, amount_cents, chain, &address)
        .await;
    let reply = match result {
        Ok(req) => format!(
            "✅ 提现申请 <code>#{}</code> 已提交：<code>${:.2}</code> → {} <code>{}</code>\n已冻结对应收益，审核打款后会在后台标记完成。",
            req.id,
            req.amount_cents as f64 / 100.0,
            req.chain,
            crate::view_support::html_escape(&req.address),
        ),
        Err(SousouError::InsufficientBalance { available, .. }) => format!(
            "⚠️ 可提现收益不足，当前可提 <code>${:.2}</code>。",
            available as f64 / 100.0
        ),
        Err(e) => {
            tracing::warn!("withdrawal request failed: {e}");
            "⚠️ 提现申请提交失败，请稍后重试。".to_string()
        }
    };
    ActionOutcome::Notice { text: reply }
}

#[cfg(test)]
mod tests {
    use sousou_core::WalletStore;
    use sousou_core::PaymentsStore;
    use super::*;
    use std::sync::Arc;

    use chrono::Duration as ChronoDuration;
    use sousou_core::{BalanceKind, BotEndpointConfig, BotProfileMode};
    use sousou_index::SearchEngine;
    use sousou_payments::{
        PaymentNotification, PaymentOrderCreated, PaymentOrderRequest, PaymentProvider,
        PaymentService, PaymentSettings, ProviderOrderStatus,
    };
    use sousou_storage::MemoryStorage;

    use crate::actions::{ActionEnv, RewardCheckPort};
    use crate::context::BotRuntimeContext;

    struct NoReward;
    #[async_trait::async_trait]
    impl RewardCheckPort for NoReward {
        async fn user_display_name(&self, _uid: i64) -> Option<String> { None }
        async fn user_bio(&self, _uid: i64) -> Option<String> { None }
        async fn channel_member(&self, _channel: &str, _uid: i64) -> Option<bool> { None }
    }

    struct FakeProvider;
    #[async_trait::async_trait]
    impl PaymentProvider for FakeProvider {
        fn id(&self) -> &'static str { "fake" }
        fn display_name(&self) -> &'static str { "Fake Pay" }
        fn currency(&self) -> &str { "usd" }
        fn token(&self) -> &str { "usdt" }
        fn network(&self) -> &str { "tron" }
        fn fiat_per_usd(&self) -> f64 { 1.0 }
        async fn create_order(&self, req: &PaymentOrderRequest) -> sousou_core::Result<PaymentOrderCreated> {
            Ok(PaymentOrderCreated {
                trade_id: format!("trade-{}", req.order_id),
                payment_url: "https://pay.example/checkout".into(),
                receive_address: None,
                actual_amount_usdt: Some(req.amount_cents as f64 / 100.0),
                expires_at: Some(chrono::Utc::now() + ChronoDuration::minutes(30)),
                raw: serde_json::json!({"fake": true}),
            })
        }
        fn verify_notification(&self, _body: &[u8]) -> sousou_core::Result<PaymentNotification> {
            Err(SousouError::Internal("not used".into()))
        }
        async fn query_status(&self, _trade_id: &str) -> sousou_core::Result<ProviderOrderStatus> {
            Ok(ProviderOrderStatus { raw_status: 0, paid: false })
        }
    }

    async fn test_ctx(preview: bool, payment: bool) -> (BotRuntimeContext, Arc<MemoryStorage>) {
        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        let payment = payment.then(|| {
            PaymentService::new(
                Arc::new(FakeProvider),
                storage.clone(),
                PaymentSettings {
                    enabled: true,
                    provider: "fake".into(),
                    min_cents: 1000,
                    max_cents: 100000,
                    credit_mode: sousou_payments::CreditMode::Actual,
                },
            )
        });
        let ctx = BotRuntimeContext {
            endpoint: BotEndpointConfig {
                token: "t".into(),
                username: "test_bot".into(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
            },
            engine,
            group_prefixes: vec![],
            public_base_url: None,
            withdraw_min_cents: 1000,
            payment,
            group_card_seen: Arc::new(dashmap::DashMap::new()),
            bot_id: 0,
            brand: crate::brand::Brand::default(),
            owner_tg_uid: None,
            env_bot_usernames: vec![],
            preview,
            pinned_menu_id: None,
        };
        (ctx, storage)
    }

    fn test_env<'a>(ctx: &'a BotRuntimeContext, reward: &'a dyn RewardCheckPort) -> ActionEnv<'a> {
        ActionEnv {
            ctx,
            uid: 42,
            display_name: "tester",
            chat_id: Some(42),
            in_private_chat: true,
           
           
           
           
            message_id: None,
            reply_to_message_id: None,
            reply_to_user_id: None,
            reward,
            channel_ops: None,
            moderation: None,
        }
    }

    #[test]
    fn wallet_action_defs_match_contract_shape() {
        assert!(recharge_options_def().validate().is_empty());
        assert!(recharge_create_order_def().validate().is_empty());
        assert!(withdraw_request_def().validate().is_empty());
        let registry = crate::compose::build_registry();
        for id in [RECHARGE_OPTIONS_ID, RECHARGE_CREATE_ORDER_ID, WITHDRAW_REQUEST_ID] {
            assert!(registry.contains(id), "missing registered action {id}");
        }
    }

    #[tokio::test]
    async fn recharge_uses_flow_inputs_and_preview_is_side_effect_free() {
        let (ctx, storage) = test_ctx(false, true).await;
        let reward = NoReward;
        let env = test_env(&ctx, &reward);
        let registry = crate::compose::registry();

        // 缺 amount → 报缺参（不再 Prompt 自收）
        let missing = registry.execute(RECHARGE_CREATE_ORDER_ID, &env, ActionInput::empty()).await;
        let ActionOutcome::Notice { text } = missing else { panic!("expected toast, got {missing:?}"); };
        assert!(text.contains("缺少充值金额"), "{text}");

        // flow 的 Ask 步送来的 amount 直接下单
        let ok = registry
            .execute(RECHARGE_CREATE_ORDER_ID, &env, ActionInput::empty().with("amount", 1250_i64))
            .await;
        let ActionOutcome::Url { url, message } = ok else {
            panic!("expected URL outcome, got {ok:?}");
        };
        assert_eq!(url, "https://pay.example/checkout");
        assert!(message.unwrap_or_default().contains("支付订单已创建"));
        let orders = storage.list_payment_orders_for_user(42, 10).await.unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].amount_cents, 1250);

        let (preview_ctx, preview_storage) = test_ctx(true, true).await;
        let preview_env = test_env(&preview_ctx, &reward);
        let preview = registry
            .execute(RECHARGE_CREATE_ORDER_ID, &preview_env, ActionInput::empty().with("amount", 5000_i64))
            .await;
        assert!(matches!(preview, ActionOutcome::Notice { .. }));
        assert!(preview_storage.list_payment_orders_for_user(42, 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn recharge_out_of_range_amount_and_missing_payment_are_reported() {
        let (ctx, _) = test_ctx(false, true).await;
        let reward = NoReward;
        let env = test_env(&ctx, &reward);
        let registry = crate::compose::registry();

        let out = registry
            .execute(RECHARGE_CREATE_ORDER_ID, &env, ActionInput::empty().with("amount", 1_i64))
            .await;
        let ActionOutcome::Notice { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("单笔充值金额需在"), "{text}");

        let (no_pay_ctx, _) = test_ctx(false, false).await;
        let no_pay_env = test_env(&no_pay_ctx, &reward);
        let out = registry
            .execute(RECHARGE_CREATE_ORDER_ID, &no_pay_env, ActionInput::empty().with("amount", 1250_i64))
            .await;
        assert!(matches!(out, ActionOutcome::Notice { .. }));
    }

    #[tokio::test]
    async fn withdraw_checks_inputs_then_freezes_balance_only_in_real_run() {
        let (ctx, storage) = test_ctx(false, false).await;
        storage
            .adjust_wallet(42, BalanceKind::Earning, 10000, "test:withdraw:fund", "test fund")
            .await
            .unwrap();
        let reward = NoReward;
        let env = test_env(&ctx, &reward);
        let registry = crate::compose::registry();

        // 缺参 → Notice（旧模型是 Prompt 自收「金额 地址」）
        let out = registry.execute(WITHDRAW_REQUEST_ID, &env, ActionInput::empty()).await;
        let ActionOutcome::Notice { text } = out else { panic!("expected toast, got {out:?}"); };
        assert!(text.contains("申请提现"), "{text}");

        let address = format!("T{}", "1".repeat(33));

        // 地址格式不合法 → Notice
        let bad = registry
            .execute(WITHDRAW_REQUEST_ID, &env, ActionInput::empty().with("amount", 2500_i64).with("address", "bad"))
            .await;
        let ActionOutcome::Notice { text } = bad else { panic!("expected toast, got {bad:?}"); };
        assert!(text.contains("无法识别"), "{text}");

        // 预览不写库
        let (preview_ctx, _) = test_ctx(true, false).await;
        let preview_env = test_env(&preview_ctx, &reward);
        let preview = registry
            .execute(
                WITHDRAW_REQUEST_ID,
                &preview_env,
                ActionInput::empty().with("amount", 2500_i64).with("address", address.clone()),
            )
            .await;
        assert!(matches!(preview, ActionOutcome::Notice { .. }));

        // 正常提交：余额冻结 2500
        let ok = registry
            .execute(
                WITHDRAW_REQUEST_ID,
                &env,
                ActionInput::empty().with("amount", 2500_i64).with("address", address.clone()),
            )
            .await;
        let ActionOutcome::Notice { text } = ok else { panic!("expected toast, got {ok:?}"); };
        assert!(text.contains("提现申请"), "{text}");
        let wallet = storage.get_wallet(42).await.unwrap();
        assert_eq!(wallet.earning_balance_cents, 7500);
        let rows = storage.list_withdrawals(Some("pending"), Some(42), 10).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].amount_cents, 2500);
    }
}
