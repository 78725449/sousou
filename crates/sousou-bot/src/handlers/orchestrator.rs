//! 多 Bot 编排模块：主 Bot / 系统 Bot / 克隆 Bot 启动、同步、巡检与托管更新。
//! 从 handlers.rs 按编排用例纵切。

use super::*;
use super::bot_launch::{dispatch_disabled_by_env, launch_bot_runtime, send_clone_success, BotLaunchSpec};
use super::orchestrator_subbots::run_sub_bot_supervisor;
pub(crate) use super::orchestrator_subbots::SubBotHandle;

/// Runs env-configured main bots plus DB-backed user sub-bots concurrently,
/// all backed by the same unified SearchEngine, menu tree and wallet ledger.
pub struct MultiBotOrchestrator {
    config: AppConfig,
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
}

impl MultiBotOrchestrator {
    pub fn new(
        config: AppConfig,
        engine: Arc<SearchEngine>,
        payment: Option<Arc<sousou_payments::PaymentService>>,
    ) -> Self {
        Self { config, engine, payment }
    }

    pub fn spawn_all(&self, shutdown: watch::Receiver<bool>, roles: &sousou_core::NodeRoleSet) {
        let enable_ingress = roles.enabled("ingress");
        let enable_jobs = roles.enabled("notifier");
        if !enable_ingress && !enable_jobs {
            info!("Bot runtime disabled on this node (ingress/notifier roles not enabled)");
            return;
        }
        // S-8 轻量断言：`SOUSOU_DISABLE_DISPATCH=1` 只在「本节点不该收更新」时才有意义。
        // 光靠它关 dispatch 而不改节点角色，会让本节点白拿 ingress 角色（idle 掉），
        // 排障时看起来像「Bot 不响应」——直接把这条组合拦下来。
        assert!(
            !(dispatch_disabled_by_env() && enable_ingress),
            "S-8: SOUSOU_DISABLE_DISPATCH=1 与 ingress 角色同时生效：本节点白拿 ingress 却不消费 getUpdates。\
             请二选一：去掉 SOUSOU_DISABLE_DISPATCH，或把角色改成不含 ingress（如 SOUSOU_NODE_ROLES=notifier）"
        );
        if dispatch_disabled_by_env() {
            warn!(
                "S-8: SOUSOU_DISABLE_DISPATCH=1 → 本节点的 dispatch 全部被关掉（粒度是进程，覆盖主 Bot 与全部子 Bot）；\
                 请确认同一 token 的 getUpdates 由唯一的另一个 ingress 节点（或 webhook）消费"
            );
        }
        if self.config.bot_endpoints.is_empty() {
            info!("No TELOXIDE_TOKEN / BOT_MATRIX_CONFIG configured; Telegram main Bots idle (sub-Bots still supervised)");
        }

        let env_usernames: Vec<String> = self
            .config
            .bot_endpoints
            .iter()
            .map(|b| b.username.clone())
            .collect();
        for ep in &self.config.bot_endpoints {
            let bot: TgBot = crate::profile::bot_for_token(&ep.token).throttle(Limits::default());
            let ep = ep.clone();
            let engine = self.engine.clone();
            let group_prefixes = self.config.group_search_prefixes.clone();
            let public_base_url = self.config.public_base_url.clone();
            let withdraw_min_cents = self.config.withdraw_min_cents;
            let payment = self.payment.clone();
            let rx = shutdown.clone();
            let env_usernames = env_usernames.clone();

            tokio::spawn(async move {
                let brand = if enable_ingress {
                    // BOT → 绑定 → 菜单 → 品牌（env 主 BOT 用自己的绑定）。
                    sousou_core::brand::brand_for_bot(engine.storage.as_ref(), &ep.username).await
                } else {
                    crate::brand::Brand::default()
                };
                let bot_profile = if enable_ingress {
                    crate::profile::load(&engine, &brand).await.resolved(&brand)
                } else {
                    crate::profile::ResolvedBotProfile {
                        name: String::new(),
                        short_description: String::new(),
                        description: String::new(),
                    }
                };
                launch_bot_runtime(BotLaunchSpec {
                    bot,
                    endpoint: ep,
                    bot_id: 0,
                    brand,
                    bot_profile,
                    engine,
                    group_prefixes,
                    public_base_url,
                    withdraw_min_cents,
                    payment,
                    shutdown: rx,
                    bind_webapp_menu: true,
                    owner_tg_uid: None,
                    env_bot_usernames: env_usernames,
                    enable_ingress,
                    enable_jobs,
                })
                .await;
            });
        }

        self.spawn_sub_bot_supervisor(shutdown, enable_ingress, enable_jobs);
    }

    fn spawn_sub_bot_supervisor(
        &self,
        shutdown: watch::Receiver<bool>,
        enable_ingress: bool,
        enable_jobs: bool,
    ) {
        let engine = self.engine.clone();
        let payment = self.payment.clone();
        let group_prefixes = self.config.group_search_prefixes.clone();
        let public_base_url = self.config.public_base_url.clone();
        let withdraw_min_cents = self.config.withdraw_min_cents;
        let env_usernames: Vec<String> = self
            .config
            .bot_endpoints
            .iter()
            .map(|b| b.username.clone())
            .collect();

        let handles: Arc<dashmap::DashMap<String, SubBotHandle>> = Arc::new(dashmap::DashMap::new());
        tokio::spawn(run_sub_bot_supervisor(
            super::orchestrator_subbots::SubBotSupervisorArgs {
                handles,
                engine,
                payment,
                group_prefixes,
                public_base_url,
                withdraw_min_cents,
                env_usernames,
                enable_ingress,
                enable_jobs,
                shutdown,
            },
        ));
    }
}

/// 系统级 BOT 对话中的「克隆机器人」Token 接收流程：删除含 Token 的消息、校验并初始化子 Bot。
pub(super) async fn clone_bot_flow(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    msg: &Message,
    user_id: i64,
    raw_text: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    if ctx.owner_tg_uid.is_some() {
        bot.send_message(msg.chat.id, "仅系统级 BOT 可以创建克隆机器人。").await?;
        return Ok(());
    }
    // 安全：先删除含 Token 的用户消息（失败不阻塞流程）。
    let _ = bot.delete_message(msg.chat.id, msg.id).await;
    let Some(token) = crate::sub_bot::extract_bot_token(raw_text) else {
        let prompt = crate::actions::ActionPrompt::new(
            crate::sub_bot::clone_prompt_text(&ctx.brand, &ctx.endpoint.username),
            crate::features::clone::actions::CLONE_TOKEN_INPUT_ID,
            "token",
            std::collections::BTreeMap::new(),
        );
        let _ = crate::handlers::action_runtime::send_prompt_for_message(
            bot, ctx, msg.chat.id, user_id, prompt,
        ).await;
        return Ok(());
    };

    let system_usernames = ctx.platform_bot_directory().await.system_usernames;
    match crate::sub_bot::bind_bot_instance(
        &ctx.engine,
        crate::sub_bot::BindScope::UserClone,
        &token,
        None,
        Some(user_id),
        &system_usernames,
        Some(&ctx.endpoint.username),
    )
    .await
    {
        Ok(inst) => {
            ctx.action_sessions.remove_persisted(user_id).await;
            send_clone_success(&bot, &ctx, msg.chat.id, user_id, &token, &inst).await?;
        }
        Err(err) => {
            let fail = format!(
                "❌ 克隆失败：{err}\n\n请重新发送有效的 Bot Token，或发送 /cancel 取消。"
            );
            let prompt = crate::actions::ActionPrompt::new(
                fail,
                crate::features::clone::actions::CLONE_TOKEN_INPUT_ID,
                "token",
                std::collections::BTreeMap::new(),
            );
            let _ = crate::handlers::action_runtime::send_prompt_for_message(
                bot, ctx, msg.chat.id, user_id, prompt,
            ).await;
        }
    }
    Ok(())
}

