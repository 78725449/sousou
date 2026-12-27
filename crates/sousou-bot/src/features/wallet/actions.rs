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

use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionOutcome, ActionPrompt, ActionRegistry};

use super::input::{parse_recharge_amount, parse_withdraw_input, withdrawal_chain_for_address};

pub const RECHARGE_OPTIONS_ID: &str = "wallet.recharge.options";
pub const RECHARGE_CREATE_ORDER_ID: &str = "wallet.recharge.create_order";
pub const WITHDRAW_REQUEST_ID: &str = "wallet.withdraw.request";

pub fn register(registry: &mut ActionRegistry) {
    registry.register(recharge_options_def(), recharge_options);
    registry.register_with_input(recharge_create_order_def(), recharge_create_order, Some(recharge_create_order_input));
    registry.register_with_input(withdraw_request_def(), withdraw_request, Some(withdraw_request_input));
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

fn recharge_create_order<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let method = input.str("method").map(str::to_string);
        let amount = input.i64("amount");
        create_recharge_outcome(env, amount, method, None).await
    })
}

fn recharge_create_order_input<'a>(
    env: &'a ActionEnv<'a>,
    session: &'a mut sousou_core::action::PendingActionSession,
    text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some(cents) = parse_recharge_amount(text) else {
            return ActionOutcome::Prompt(prompt_recharge_error(
                env,
                "⚠️ 金额格式不正确，请输入数字，例如 <code>12.5</code>；发送 /cancel 取消。",
                session,
            ));
        };
        let method = session
            .partial_inputs
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_string);
        create_recharge_outcome(env, Some(cents), method, Some(session)).await
    })
}

async fn create_recharge_outcome(
    env: &ActionEnv<'_>,
    amount: Option<i64>,
    method: Option<String>,
    session: Option<&sousou_core::action::PendingActionSession>,
) -> ActionOutcome {
        let Some(payment) = env.ctx.payment() else {
        return ActionOutcome::Toast {
            text: "⚠️ 当前实例未配置在线支付，请联系管理员手动充值。".into(),
        };
    };
    if let Some(method) = method.as_deref() {
        if method != "usdt" {
            return ActionOutcome::Toast {
                text: format!("⚠️ 当前实例暂不支持支付方式：{method}"),
            };
        }
    }
    let settings = payment.settings();
    let min_usdt = settings.min_cents as f64 / 100.0;
    let max_usdt = settings.max_cents as f64 / 100.0;
    let Some(cents) = amount else {
        return ActionOutcome::Prompt(ActionPrompt::new(
            format!(
                "✏️ <b>请输入要充值的金额（USDT）</b>\n\n直接发送数字即可，例如 <code>12.5</code> 或 <code>$20</code>。\n范围：<code>${:.2} – ${:.2}</code>。\n发送 /cancel 取消。",
                min_usdt, max_usdt
            ),
            RECHARGE_CREATE_ORDER_ID,
            "recharge_amount",
            session.map(|s| s.partial_inputs.clone()).unwrap_or_default(),
        ));
    };
    if cents < settings.min_cents || cents > settings.max_cents {
        let message = format!(
            "⚠️ 单笔充值金额需在 ${:.2} – ${:.2} 之间，请重新输入或发送 /cancel 取消。",
            min_usdt, max_usdt
        );
        return match session {
            Some(session) => ActionOutcome::Prompt(prompt_recharge_error(env, &message, session)),
            None => ActionOutcome::Toast { text: message },
        };
    }
    if env.preview() {
        return ActionOutcome::Toast {
            text: format!("预览：将创建充值订单（${:.2}），未产生真实支付。", cents as f64 / 100.0),
        };
    }
    match payment.create_order(env.uid, cents).await {
        Ok(order) => {
            let url = order.payment_url.clone().unwrap_or_default();
            if url.is_empty() {
                return ActionOutcome::Toast {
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
        Err(e) => ActionOutcome::Toast {
            text: format!("⚠️ 创建支付订单失败：{e}"),
        },
    }
}

fn prompt_recharge_error(
    _env: &ActionEnv<'_>,
    message: &str,
    session: &sousou_core::action::PendingActionSession,
) -> ActionPrompt {
    ActionPrompt::new(
        message,
        RECHARGE_CREATE_ORDER_ID,
        "recharge_amount",
        session.partial_inputs.clone(),
    )
}

fn withdraw_request<'a>(env: &'a ActionEnv<'a>, input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move {
        let amount = input.i64("amount");
        let address = input.str("address").map(str::to_string);
        withdraw_outcome(env, amount, address, None).await
    })
}

fn withdraw_request_input<'a>(
    env: &'a ActionEnv<'a>,
    session: &'a mut sousou_core::action::PendingActionSession,
    text: &'a str,
) -> ActionFuture<'a> {
    Box::pin(async move {
        let Some((amount, address)) = parse_withdraw_input(text) else {
            return ActionOutcome::Prompt(prompt_withdraw_error(
                env,
                "⚠️ 请按「金额 收款地址」发送，例如 <code>10 T...</code>；发送 /cancel 取消。",
                session,
            ));
        };
        withdraw_outcome(env, Some(amount), Some(address), Some(session)).await
    })
}

async fn withdraw_outcome(
    env: &ActionEnv<'_>,
    amount: Option<i64>,
    address: Option<String>,
    session: Option<&sousou_core::action::PendingActionSession>,
) -> ActionOutcome {
    let min_usdt = env.ctx.withdraw_min_cents() as f64 / 100.0;
    let usage = format!(
        "💸 <b>申请提现</b>\n\n请发送：<code>金额 收款地址</code>\n例如：<code>10 T...</code>（USDT-TRC20）或 <code>10 UQ...</code>（TON）\n\n• 单笔最低 <code>${:.2}</code>\n• 提交后冻结对应收益，管理员审核通过后打款\n• 发送 /cancel 取消",
        min_usdt
    );
    let (Some(amount_cents), Some(address)) = (amount, address) else {
        return ActionOutcome::Prompt(ActionPrompt::new(
            usage,
            WITHDRAW_REQUEST_ID,
            "withdraw_request",
            session.map(|s| s.partial_inputs.clone()).unwrap_or_default(),
        ));
    };
    if address.trim().is_empty() {
        let prompt = match session {
            Some(session) => prompt_withdraw_error(env, &usage, session),
            None => ActionPrompt::new(
                usage,
                WITHDRAW_REQUEST_ID,
                "withdraw_request",
                BTreeMap::new(),
            ),
        };
        return ActionOutcome::Prompt(prompt);
    }
    if amount_cents < env.ctx.withdraw_min_cents() {
        let message = format!("⚠️ 单笔最低提现 <code>${:.2}</code>，请重新输入或发送 /cancel 取消。", min_usdt);
        return match session {
            Some(session) => ActionOutcome::Prompt(prompt_withdraw_error(env, &message, session)),
            None => ActionOutcome::Toast { text: message },
        };
    }
    let Some(chain) = withdrawal_chain_for_address(&address) else {
        let message = "⚠️ 收款地址格式无法识别：请填写 USDT-TRC20（T 开头 34 位）或 TON 地址。".to_string();
        return match session {
            Some(session) => ActionOutcome::Prompt(prompt_withdraw_error(env, &message, session)),
            None => ActionOutcome::Toast { text: message },
        };
    };
    if env.preview() {
        return ActionOutcome::Toast {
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
    if let Some(session) = session {
        if session.prompt_message_id > 0 {
            return ActionOutcome::EditPromptText {
                prompt_id: session.prompt_message_id,
                text: reply,
            };
        }
    }
    ActionOutcome::Toast { text: reply }
}

fn prompt_withdraw_error(
    _env: &ActionEnv<'_>,
    message: &str,
    session: &sousou_core::action::PendingActionSession,
) -> ActionPrompt {
    ActionPrompt::new(
        message,
        WITHDRAW_REQUEST_ID,
        "withdraw_request",
        session.partial_inputs.clone(),
    )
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
            action_sessions: Arc::new(crate::actions::PendingActionSessions::new()),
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
            page_id: None,
            button_id: None,
            origin_page_id: None,
            origin_region_key: None,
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
    async fn recharge_prompts_then_creates_order_and_preview_is_side_effect_free() {
        let (ctx, storage) = test_ctx(false, true).await;
        let reward = NoReward;
        let env = test_env(&ctx, &reward);
        let registry = crate::compose::registry();

        let first = registry.execute(RECHARGE_CREATE_ORDER_ID, &env, ActionInput::empty()).await;
        let ActionOutcome::Prompt(prompt) = first else {
            panic!("expected prompt, got {first:?}");
        };
        assert_eq!(prompt.session.action_id.as_str(), RECHARGE_CREATE_ORDER_ID);
        assert_eq!(prompt.session.step, "recharge_amount");

        let mut session = prompt.session;
        let second = registry
            .handle_input(&env, &mut session, "12.5")
            .await;
        let ActionOutcome::Url { url, message } = second else {
            panic!("expected URL outcome, got {second:?}");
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
        assert!(matches!(preview, ActionOutcome::Toast { .. }));
        assert!(preview_storage.list_payment_orders_for_user(42, 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn recharge_invalid_input_keeps_prompting_and_missing_payment_is_reported() {
        let (ctx, _) = test_ctx(false, true).await;
        let reward = NoReward;
        let env = test_env(&ctx, &reward);
        let registry = crate::compose::registry();
        let mut session = sousou_core::action::PendingActionSession {
            action_id: ActionId::new(RECHARGE_CREATE_ORDER_ID),
            step: "recharge_amount".into(),
            partial_inputs: BTreeMap::new(),
            prompt_message_id: 7,
            expires_at_unix_ms: 0,
        };
        let out = registry.handle_input(&env, &mut session, "abc").await;
        let ActionOutcome::Prompt(prompt) = out else {
            panic!("invalid amount should keep prompting, got {out:?}");
        };
        assert!(prompt.text.contains("格式不正确"));

        let (no_pay_ctx, _) = test_ctx(false, false).await;
        let no_pay_env = test_env(&no_pay_ctx, &reward);
        let out = registry.execute(RECHARGE_CREATE_ORDER_ID, &no_pay_env, ActionInput::empty()).await;
        assert!(matches!(out, ActionOutcome::Toast { .. }));
    }

    #[tokio::test]
    async fn withdraw_checks_input_then_freezes_balance_only_in_real_run() {
        let (ctx, storage) = test_ctx(false, false).await;
        storage
            .adjust_wallet(42, BalanceKind::Earning, 10000, "test:withdraw:fund", "test fund")
            .await
            .unwrap();
        let reward = NoReward;
        let env = test_env(&ctx, &reward);
        let registry = crate::compose::registry();

        let first = registry.execute(WITHDRAW_REQUEST_ID, &env, ActionInput::empty()).await;
        let ActionOutcome::Prompt(prompt) = first else {
            panic!("expected withdrawal prompt, got {first:?}");
        };
        assert_eq!(prompt.session.action_id.as_str(), WITHDRAW_REQUEST_ID);
        let mut session = prompt.session;
        session.prompt_message_id = 99;

        let invalid = registry.handle_input(&env, &mut session, "10").await;
        assert!(matches!(invalid, ActionOutcome::Prompt(_)));

        let (preview_ctx, _) = test_ctx(true, false).await;
        let preview_env = test_env(&preview_ctx, &reward);
        let address = format!("T{}", "1".repeat(33));
        let preview = registry
            .execute(
                WITHDRAW_REQUEST_ID,
                &preview_env,
                ActionInput::empty().with("amount", 2500_i64).with("address", address.clone()),
            )
            .await;
        assert!(matches!(preview, ActionOutcome::Toast { .. }));

        let ok = registry
            .handle_input(&env, &mut session, &format!("25 {}", address))
            .await;
        let ActionOutcome::EditPromptText { prompt_id, text } = ok else {
            panic!("expected edit prompt result, got {ok:?}");
        };
        assert_eq!(prompt_id, 99);
        assert!(text.contains("提现申请"));
        let wallet = storage.get_wallet(42).await.unwrap();
        assert_eq!(wallet.earning_balance_cents, 7500);
        let rows = storage.list_withdrawals(Some("pending"), Some(42), 10).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].amount_cents, 2500);
    }
}
