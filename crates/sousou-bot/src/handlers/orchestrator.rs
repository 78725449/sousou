//! 多 Bot 编排模块：主 Bot / 系统 Bot / 克隆 Bot 启动、同步、巡检与托管更新。
//! 从 handlers.rs 按编排用例纵切。

use super::*;

/// 子 Bot 同步周期：定时从 `bot_instances` 读取启用实例，动态拉起/停止 polling。
const SUB_BOT_SYNC_INTERVAL: Duration = Duration::from_secs(20);
/// 子 Bot 资料巡检周期：发现用户经 BotFather 改掉名称/简介/描述后暂停收益并通知。
const SUB_BOT_PROFILE_SWEEP_INTERVAL: Duration = Duration::from_secs(600);

#[derive(Clone)]
struct SubBotHandle {
    stop: watch::Sender<bool>,
    /// token_cipher 指纹：Token 被替换时重启该实例。
    fingerprint: String,
}

struct BotLaunchSpec {
    bot: TgBot,
    endpoint: BotEndpointConfig,
    bot_id: i64,
    brand: crate::brand::Brand,
    bot_profile: crate::profile::ResolvedBotProfile,
    engine: Arc<SearchEngine>,
    group_prefixes: Vec<String>,
    public_base_url: Option<String>,
    withdraw_min_cents: i64,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    shutdown: watch::Receiver<bool>,
    /// 仅平台自营 Bot 下发 MiniApp 菜单按钮；用户子 Bot 的 Token 由用户掌握，不能作为平台身份签名源。
    bind_webapp_menu: bool,
    /// 用户克隆 BOT 的受益人；系统级/环境变量 BOT 为 None。
    owner_tg_uid: Option<i64>,
    /// 环境变量配置的主 BOT 用户名（克隆回跳与系统 BOT 冲突校验共用）。
    env_bot_usernames: Vec<String>,
    /// D03：角色拆分——ingress 负责收更新/处理消息；notifier 负责出站 job worker。
    enable_ingress: bool,
    enable_jobs: bool,
}

/// S-8 开关：显式声明「本节点不消费 getUpdates」。
///
/// 同一 bot token 的 `getUpdates` 只能有一个消费方（多节点同时 poll 会抢更新 / 丢更新 / 429），
/// 集群里请只让一个 ingress 节点跑 dispatch（`SOUSOU_NODE_ROLES`），其它节点只拿 `notifier` 等角色；
/// 万一同一个 token 已经在别处消费（或本节点改接 webhook），用 `SOUSOU_DISABLE_DISPATCH=1`
/// 关掉本进程全部 Bot 的 dispatch（**注意粒度是整个进程，不是单个 token**）。
fn dispatch_disabled_by_env() -> bool {
    matches!(
        std::env::var("SOUSOU_DISABLE_DISPATCH").as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes")
    )
}

/// 主 Bot（env 配置）与用户子 Bot（DB 实例）共用的唯一启动器：
/// 同一 dispatcher / handler / 菜单 / 页面 / 搜索引擎，只替换渠道身份与资料。
async fn launch_bot_runtime(spec: BotLaunchSpec) {
    let BotLaunchSpec {
        bot,
        endpoint,
        bot_id,
        brand,
        bot_profile,
        engine,
        group_prefixes,
        public_base_url,
        withdraw_min_cents,
        payment,
        mut shutdown,
        bind_webapp_menu,
        owner_tg_uid,
        env_bot_usernames,
        enable_ingress,
        enable_jobs,
    } = spec;
    let uname = endpoint.username.clone();
    if !enable_ingress {
        // 通知/出站节点：不轮询更新、不改资料，只消费共享 bot_jobs 队列。
        if enable_jobs {
            info!("Launching notifier-only Bot @{uname} (shared bot_jobs worker; no update polling)");
            crate::jobs::spawn_worker(bot, engine, uname, shutdown);
        }
        return;
    }
    info!("Launching Telegram Bot @{} (mode={:?})", uname, endpoint.profile_mode);
    let bot_id = if bot_id > 0 {
        bot_id
    } else {
        bot.get_me().await.map(|m| m.id.0 as i64).unwrap_or(0)
    };
    let ctx = BotRuntimeContext {
        endpoint: endpoint.clone(),
        engine: engine.clone(),
        group_prefixes,
        public_base_url: public_base_url.clone(),
        withdraw_min_cents,
        payment,
        // S-2：运行时上下文绑定 storage，待续会话的内存快路径外再镜像到 KV
        // （`action_session:{uid}`），进程重启后可恢复、多节点可共享。
        action_sessions: Arc::new(crate::actions::PendingActionSessions::with_storage(
            engine.storage.clone(),
        )),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id,
        brand: brand.clone(),
        owner_tg_uid,
        env_bot_usernames,
        preview: false,
        // 运行中的 BOT 不做菜单固定：按自己的绑定解析（BOT → 绑定 → 菜单 → 品牌）。
        pinned_menu_id: None,
    };

    if owner_tg_uid.is_some() {
        // 用户克隆 BOT：资料归用户维护，平台只校验；违规立即停用并通知，不在启动时覆盖。
        if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, true).await {
            tracing::warn!("sub-bot @{uname} disabled by profile guard at startup");
            return;
        }
        configure_bot_commands(&bot, &brand).await;
    } else {
        configure_bot_profile(&bot, &brand, &bot_profile, &endpoint.token).await;
    }

    if bind_webapp_menu {
        if let Some(base) = public_base_url {
            if base.starts_with("https://") {
                let feed_url_str = format!("{}/feed", base.trim_end_matches('/'));
                if let Ok(parsed_url) = Url::parse(&feed_url_str) {
                    let menu_btn = MenuButton::WebApp {
                        text: ctx.brand.menu_button_text(),
                        web_app: WebAppInfo { url: parsed_url },
                    };
                    match bot.set_chat_menu_button().menu_button(menu_btn).await {
                        Ok(_) => info!("Bound Telegram Mini App MenuButton -> {feed_url_str} on @{uname}"),
                        Err(e) => warn!("Failed to bind Mini App MenuButton on @{uname}: {e}"),
                    }
                }
            }
        }
    }

    // 通用出站任务调度器（延迟删除 / 通知等）：notifier 角色开启时启动。
    if enable_jobs {
        let job_rx = shutdown.clone();
        crate::jobs::spawn_worker(bot.clone(), engine.clone(), uname.clone(), job_rx);
    }

    let handler = dptree::entry()
        .branch(Update::filter_message().endpoint(handle_message))
        .branch(Update::filter_edited_message().endpoint(handle_edited_message))
        .branch(Update::filter_channel_post().endpoint(handle_channel_post))
        .branch(Update::filter_edited_channel_post().endpoint(handle_channel_post))
        // C-3：reaction 事件（匿名总数 / 单用户增删）→ 更新文档 reactions 计数。
        .branch(Update::filter_message_reaction_count_updated().endpoint(handle_reaction_count))
        .branch(Update::filter_message_reaction_updated().endpoint(handle_reaction))
        .branch(Update::filter_callback_query().endpoint(crate::callbacks::handle_callback))
        .branch(Update::filter_inline_query().endpoint(handle_inline_query))
        .branch(Update::filter_chosen_inline_result().endpoint(handle_chosen_inline_result))
        .branch(Update::filter_my_chat_member().endpoint(handle_my_chat_member))
        .branch(Update::filter_chat_member().endpoint(handle_chat_member))
        .branch(Update::filter_chat_join_request().endpoint(handle_chat_join_request))
        // Bot API 10.5 managed_bot：teloxide 0.17 未识别该类型，以原始 JSON 保留在 Error(Value) 中。
        .branch(
            dptree::filter_map(|update: teloxide::types::Update| match update.kind {
                teloxide::types::UpdateKind::Error(v) if v.get("managed_bot").is_some() => Some(v),
                _ => None,
            })
            .endpoint(handle_managed_bot_update),
        );

    // ---------------------------------------------------------------------------------
    // S-8：同一 bot **token** 只能有**一个** getUpdates 消费方。
    //
    // Telegram Bot API 的长轮询（`getUpdates`）对同一个 token 只支持一个有效消费者：
    // 两个节点同时 poll 会互相抢更新、offset 被对方覆盖、触发 429，并可能丢更新 / 重复处理
    // （见 docs/bot-update-queue-evaluation.md §C「多节点各自 poll 同一 Token」= 不可行）。
    // 多节点部署时必须**只让一个 ingress 节点跑 dispatch**（其余节点用 `SOUSOU_NODE_ROLES`
    // 只给 `notifier` / `crawler` 等角色），或者改接 webhook。
    // 这里没有单实例栅栏（本轮只做文档 + 断言 + 一个显式开关，不做真栅栏）。
    // 注意隔离粒度是 token 而非进程：`SOUSOU_DISABLE_DISPATCH=1` 会让本节点**所有** Bot
    // （主 Bot + 子 Bot）都不消费 getUpdates，所以它只适合「本节点完全不接更新」的部署。
    // ---------------------------------------------------------------------------------
    if dispatch_disabled_by_env() {
        // 轻量防御：显式要求本节点不消费 getUpdates（同一 token 已在另一个 ingress 节点跑，
        // 或本节点接的是 webhook）。出站 job worker 仍按 `enable_jobs` 工作，只是不轮询更新。
        warn!(
            "S-8: SOUSOU_DISABLE_DISPATCH=1 → @{uname} 跳过 getUpdates/dispatch（同一 token 的更新必须由唯一的其它消费方处理）"
        );
        return;
    }

    let mut dispatcher = Dispatcher::builder(bot.clone(), handler)
        .dependencies(dptree::deps![ctx])
        .build();

    let token = dispatcher.shutdown_token();
    tokio::spawn(async move {
        let _ = shutdown.changed().await;
        let _ = token.shutdown();
    });

    if owner_tg_uid.is_none() {
        // 系统级 BOT：用原始长轮询监听器显式订阅 managed_bot，其余行为与 teloxide 默认轮询一致。
        let _ = bot.delete_webhook().await;
        let raw_bot = crate::profile::bot_for_token(&endpoint.token);
        let listener = crate::managed_bots::ManagedBotPolling::new(raw_bot);
        let error_handler = teloxide::error_handlers::LoggingErrorHandler::with_custom_text(
            "An error from the update listener",
        );
        dispatcher.dispatch_with_listener(listener, error_handler).await;
    } else {
        dispatcher.dispatch().await;
    }
    // S-8 提醒（只记录、不修复）：`dispatch*()` 正常路径只在 `shutdown` 触发后才返回。
    // 若它**提前**返回，最常见的原因是同一 token 被另一个节点/进程同时 `getUpdates`
    // （Telegram 回 409 Conflict）。代码没有单实例栅栏，所以这里只能靠日志暴露：
    // 排查「Bot 静默不响应」时看这条。
    warn!(
        "S-8: @{uname} 的 dispatch 已返回（正常只在 shutdown 后出现）——若服务仍在运行，检查是否有另一个进程/节点用同一 token 在 getUpdates（Telegram 回 409 Conflict）"
    );
}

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
        mut shutdown: watch::Receiver<bool>,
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

        tokio::spawn(async move {
            let handles: Arc<dashmap::DashMap<String, SubBotHandle>> = Arc::new(dashmap::DashMap::new());
            let mut sync_ticker = tokio::time::interval(SUB_BOT_SYNC_INTERVAL);
            sync_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let sweep_start = tokio::time::Instant::now() + SUB_BOT_PROFILE_SWEEP_INTERVAL;
            let mut sweep_ticker = tokio::time::interval_at(sweep_start, SUB_BOT_PROFILE_SWEEP_INTERVAL);
            sweep_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = sync_ticker.tick() => {
                        sync_sub_bot_instances(
                            &handles,
                            &engine,
                            &payment,
                            &group_prefixes,
                            &public_base_url,
                            withdraw_min_cents,
                            &env_usernames,
                            enable_ingress,
                            enable_jobs,
                        ).await;
                    }
                    _ = sweep_ticker.tick() => {
                        if enable_ingress {
                            sweep_sub_bot_profiles(&handles, &engine).await;
                        }
                    }
                }
            }
            for entry in handles.iter() {
                let _ = entry.value().stop.send(true);
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
async fn sync_sub_bot_instances(
    handles: &Arc<dashmap::DashMap<String, SubBotHandle>>,
    engine: &Arc<SearchEngine>,
    payment: &Option<Arc<sousou_payments::PaymentService>>,
    group_prefixes: &[String],
    public_base_url: &Option<String>,
    withdraw_min_cents: i64,
    env_usernames: &[String],
    enable_ingress: bool,
    enable_jobs: bool,
) {
    let instances = match engine.storage.list_bot_instances().await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("sub-bot supervisor: list_bot_instances failed: {e}");
            return;
        }
    };
    let active: std::collections::HashMap<String, BotInstance> = instances
        .into_iter()
        .filter(|i| i.is_active)
        .map(|i| (i.bot_username.clone(), i))
        .collect();

    // 1) 停掉已禁用 / 被删除 / Token 已更换的实例。
    let running: Vec<String> = handles.iter().map(|e| e.key().clone()).collect();
    for key in running {
        let stop = match active.get(&key) {
            None => true,
            Some(inst) => handles
                .get(&key)
                .map(|h| h.fingerprint != inst.token_cipher)
                .unwrap_or(false),
        };
        if stop {
            if let Some((_, handle)) = handles.remove(&key) {
                let _ = handle.stop.send(true);
                info!("Stopped sub-bot @{key}");
            }
        }
    }

    if active.is_empty() {
        return;
    }
    // 2) 拉起新增 / 重启后的实例；与主 Bot 共用同一套 launch_bot_runtime。
    // 品牌按 BOT 逐个解析（BOT → 绑定 → 菜单 → 品牌），克隆 BOT 继承父系统 BOT 的菜单。
    for (key, inst) in active {
        if handles.contains_key(&key) {
            continue;
        }
        let brand = sousou_core::brand::brand_for_bot(engine.storage.as_ref(), &inst.bot_username).await;
        // 资料模板是全局的（`_brand` 未参与渲染），按需取一次即可。
        let global_profile = crate::profile::load(engine, &brand).await;
        let token = match crate::token_crypto::decrypt_token(&inst.token_cipher) {
            Ok(token) => token,
            Err(e) => {
                warn!("sub-bot @{key}: token decrypt failed: {e}");
                continue;
            }
        };
        let (stop_tx, stop_rx) = watch::channel(false);
        handles.insert(
            key.clone(),
            SubBotHandle {
                stop: stop_tx,
                fingerprint: inst.token_cipher.clone(),
            },
        );
        let expected = crate::profile::named_profile(&global_profile, &brand, &inst.bot_name);
        let bot = crate::profile::bot_for_token(&token).throttle(Limits::default());
        let endpoint = BotEndpointConfig {
            token,
            username: inst.bot_username.clone(),
            profile_mode: inst.profile_mode,
            companion_bot_username: inst.companion_bot_username.clone(),
        };
        tokio::spawn(launch_bot_runtime(BotLaunchSpec {
            bot,
            endpoint,
            bot_id: inst.bot_id.unwrap_or(0),
            brand: brand.clone(),
            bot_profile: expected,
            engine: engine.clone(),
            group_prefixes: group_prefixes.to_vec(),
            public_base_url: public_base_url.clone(),
            withdraw_min_cents,
            payment: payment.clone(),
            shutdown: stop_rx,
            bind_webapp_menu: false,
            owner_tg_uid: inst.owner_tg_uid,
            env_bot_usernames: env_usernames.to_vec(),
            enable_ingress,
            enable_jobs,
        }));
        info!("Started sub-bot @{key} (owner={:?})", inst.owner_tg_uid);
    }
}

/// 资料巡检：只对当前 active 实例读取 Telegram 实际资料并与平台期望比对。
/// 网络失败不误判为漂移；发现漂移则置 `profile_aligned=false`、`revenue_enabled=false`，
/// 并仅在同一次“对齐 -> 漂移”转换时通知绑定人；恢复一致后自动重新启用。
async fn sweep_sub_bot_profiles(handles: &Arc<dashmap::DashMap<String, SubBotHandle>>, engine: &Arc<SearchEngine>) {
    let instances = match engine.storage.list_bot_instances().await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("sub-bot profile sweep: list failed: {e}");
            return;
        }
    };
    if instances.is_empty() {
        return;
    }
    // 每个实例按自己的菜单解析品牌（BOT → 绑定 → 菜单 → 品牌）。
    let global_profile = crate::profile::load(engine, &sousou_core::brand::Brand::default()).await;

    for inst in instances.into_iter().filter(|i| i.is_active) {
        if !handles.contains_key(&inst.bot_username) {
            continue;
        }
        let brand = sousou_core::brand::brand_for_bot(engine.storage.as_ref(), &inst.bot_username).await;
        let token = match crate::token_crypto::decrypt_token(&inst.token_cipher) {
            Ok(token) => token,
            Err(_) => continue,
        };
        let name_valid = crate::profile::validate_sub_bot_name(&inst.bot_name, &brand);
        let expected = crate::profile::named_profile(
            &global_profile,
            &brand,
            name_valid.as_deref().unwrap_or(&inst.bot_name),
        );
        let actual = match crate::profile::fetch_profile(&token).await {
            Ok(actual) => actual,
            Err(e) => {
                warn!("sub-bot @{} profile fetch failed: {e}", inst.bot_username);
                continue;
            }
        };
        let mut drift: Vec<String> = Vec::new();
        if name_valid.is_err() {
            drift.push("name".to_string());
        }
        for field in expected.diff(&actual) {
            if !drift.iter().any(|f| f == field) {
                drift.push(field.to_string());
            }
        }
        let aligned = drift.is_empty();
        let revenue_enabled = aligned;
        if aligned == inst.profile_aligned && revenue_enabled == inst.revenue_enabled {
            continue;
        }
        let _ = engine
            .storage
            .set_bot_instance_profile_state(
                &inst.bot_username,
                aligned,
                &drift,
                revenue_enabled,
            )
            .await;
        if aligned {
            info!("sub-bot @{} profile realigned; revenue restored", inst.bot_username);
        } else {
            warn!(
                "sub-bot @{} profile drift detected: {}",
                inst.bot_username,
                drift.join(",")
            );
            if inst.profile_aligned {
                if let Some(owner) = inst.owner_tg_uid.filter(|uid| *uid > 0) {
                    // 主动推送统一走通知层（事件身份幂等；瞬时失败重试）。
                    let fields = drift.join(" / ");
                    crate::jobs::enqueue_notify(
                        engine.storage.as_ref(),
                        &brand.name,
                        owner,
                        "sub_bot_drift",
                        serde_json::json!({
                            "机器人用户名": inst.bot_username,
                            "字段": fields,
                        }),
                        &format!("sub_bot_drift:{}:{owner}", inst.bot_username),
                        None,
                    )
                    .await;
                }
            }
        }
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

/// 克隆成功回执 + 使用规则推送（手动转发 Token 与 Telegram Managed Bots 快捷创建共用唯一实现）。
async fn send_clone_success(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    chat_id: teloxide::types::ChatId,
    user_id: i64,
    token: &str,
    inst: &BotInstance,
) -> std::result::Result<(), teloxide::RequestError> {
    let rules = crate::sub_bot::usage_rules(&ctx.brand);
    let child_bot = crate::profile::bot_for_token(token);
    let pushed = child_bot
        .send_message(UserId(user_id as u64), &rules)
        .await
        .is_ok();
    let reply = crate::sub_bot::clone_success_text(&ctx.brand, inst, pushed);
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    if let Ok(url) = format!("https://t.me/{}", inst.bot_username).parse() {
        rows.push(vec![InlineKeyboardButton::url("🤖 打开机器人", url)]);
    }
    bot.send_message(chat_id, reply)
        .parse_mode(ParseMode::Html)
        .disable_link_preview(true)
        .reply_markup(InlineKeyboardMarkup::new(rows))
        .await?;
    if !pushed {
        bot.send_message(chat_id, rules).await?;
    }
    Ok(())
}

/// Telegram Managed Bots：用户通过「点击此处」创建受管 BOT 后，系统 BOT 收到 `managed_bot` 更新。
/// 用 manager 令牌调 `getManagedBotToken` 取 Token 并自动走同一套用户克隆绑定流程。
async fn handle_managed_bot_update(
    bot: TgBot,
    value: serde_json::Value,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    if ctx.owner_tg_uid.is_some() {
        return Ok(());
    }
    let Some(ev) = crate::managed_bots::parse_managed_bot_update(&value) else {
        return Ok(());
    };
    let chat_id = teloxide::types::ChatId(ev.creator_uid);
    let token = match crate::managed_bots::fetch_managed_bot_token(&ctx.endpoint.token, ev.bot_id)
        .await
    {
        Ok(token) => token,
        Err(e) => {
            warn!("managed bot @{} token fetch failed: {e}", ev.bot_username);
            let _ = bot
                .send_message(
                    chat_id,
                    format!(
                        "❌ 机器人 @{} 创建成功，但平台获取 Token 失败：{e}
请改用手动方式：把 @BotFather 的 Token 消息转发给我。",
                        ev.bot_username
                    ),
                )
                .await;
            return Ok(());
        }
    };
    let system_usernames = ctx.platform_bot_directory().await.system_usernames;
    match crate::sub_bot::bind_bot_instance(
        &ctx.engine,
        crate::sub_bot::BindScope::UserClone,
        &token,
        None,
        Some(ev.creator_uid),
        &system_usernames,
        Some(&ctx.endpoint.username),
    )
    .await
    {
        Ok(inst) => {
            let _ = send_clone_success(&bot, &ctx, chat_id, ev.creator_uid, &token, &inst).await;
        }
        Err(e) => {
            warn!("managed bot @{} bind failed: {e}", ev.bot_username);
            let _ = bot
                .send_message(
                    chat_id,
                    format!("❌ 机器人 @{} 绑定失败：{e}", ev.bot_username),
                )
                .await;
        }
    }
    Ok(())
}
