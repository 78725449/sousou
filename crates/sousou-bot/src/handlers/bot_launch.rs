//! Bot 启动器：`BotLaunchSpec` 与唯一启动路径 `launch_bot_runtime`。
//!
//! 主 Bot（env 配置）与用户子 Bot（DB 实例）共用本文件；`orchestrator.rs`（主 Bot / 编排）
//! 与 `orchestrator_subbots.rs`（子 Bot 监管）都只向下依赖本文件，二者不再互相引用。

use super::*;

pub(crate) struct BotLaunchSpec {
    pub(super) bot: TgBot,
    pub(super) endpoint: BotEndpointConfig,
    pub(super) bot_id: i64,
    pub(super) brand: crate::brand::Brand,
    pub(super) bot_profile: crate::profile::ResolvedBotProfile,
    pub(super) engine: Arc<SearchEngine>,
    pub(super) group_prefixes: Vec<String>,
    pub(super) public_base_url: Option<String>,
    pub(super) withdraw_min_cents: i64,
    pub(super) payment: Option<Arc<sousou_payments::PaymentService>>,
    pub(super) shutdown: watch::Receiver<bool>,
    /// 仅平台自营 Bot 下发 MiniApp 菜单按钮；用户子 Bot 的 Token 由用户掌握，不能作为平台身份签名源。
    pub(super) bind_webapp_menu: bool,
    /// 用户克隆 BOT 的受益人；系统级/环境变量 BOT 为 None。
    pub(super) owner_tg_uid: Option<i64>,
    /// 环境变量配置的主 BOT 用户名（克隆回跳与系统 BOT 冲突校验共用）。
    pub(super) env_bot_usernames: Vec<String>,
    /// D03：角色拆分——ingress 负责收更新/处理消息；notifier 负责出站 job worker。
    pub(super) enable_ingress: bool,
    pub(super) enable_jobs: bool,
}

/// S-8 开关：显式声明「本节点不消费 getUpdates」。
///
/// 同一 bot token 的 `getUpdates` 只能有一个消费方（多节点同时 poll 会抢更新 / 丢更新 / 429），
/// 集群里请只让一个 ingress 节点跑 dispatch（`SOUSOU_NODE_ROLES`），其它节点只拿 `notifier` 等角色；
/// 万一同一个 token 已经在别处消费（或本节点改接 webhook），用 `SOUSOU_DISABLE_DISPATCH=1`
/// 关掉本进程全部 Bot 的 dispatch（**注意粒度是整个进程，不是单个 token**）。
pub(super) fn dispatch_disabled_by_env() -> bool {
    matches!(
        std::env::var("SOUSOU_DISABLE_DISPATCH").as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE") | Ok("yes")
    )
}

/// 主 Bot（env 配置）与用户子 Bot（DB 实例）共用的唯一启动器：
/// 同一 dispatcher / handler / 菜单 / 页面 / 搜索引擎，只替换渠道身份与资料。
pub(super) async fn launch_bot_runtime(spec: BotLaunchSpec) {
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
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id,
        brand: brand.clone(),
        owner_tg_uid,
        env_bot_usernames,
        preview: false,
        // 运行中的 BOT 不做菜单固定：按自己的绑定解析（BOT → 绑定 → 菜单 → 品牌）。
        pinned_menu_id: None,
    };

    // 该 BOT 菜单的编排覆盖（`command.description` 覆盖 → `/` 命令菜单的说明）。
    let menu_overrides = {
        let menu_id = match &ctx.pinned_menu_id {
            Some(id) => *id,
            None => sousou_core::menu::resolve::resolve_bot_menu_by_storage(
                ctx.engine.storage.as_ref(),
                &ctx.endpoint.username,
                &ctx.env_bot_usernames,
            )
            .await
            .menu
            .map(|m| m.id)
            .unwrap_or(0),
        };
        if menu_id > 0 {
            ctx.engine
                .storage
                .list_copy_overrides(menu_id)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    };

    if owner_tg_uid.is_some() {
        // 用户克隆 BOT：资料归用户维护，平台只校验；违规立即停用并通知，不在启动时覆盖。
        if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, true).await {
            tracing::warn!("sub-bot @{uname} disabled by profile guard at startup");
            return;
        }
        configure_bot_commands(&bot, &brand, &menu_overrides).await;
    } else {
        configure_bot_profile(&bot, &brand, &menu_overrides, &bot_profile, &endpoint.token).await;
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
        // Bot API 10.5 managed_bot：teloxide 标准类型 `UpdateKind::ManagedBot(ManagedBotUpdated)`；
        // dispatcher 会把它加进 allowed_updates（由 dptree handler description 推导）。
        .branch(Update::filter_managed_bot().endpoint(handle_managed_bot_update));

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

    // 系统级 BOT 与克隆 BOT 走同一条 teloxide 标准轮询路径：`dispatch()` 内部用
    // `polling_default`（先 `delete_webhook_if_setup`，再由 handler description 推导
    // `allowed_updates`）。`managed_bot` 由 `Update::filter_managed_bot()` 分支自动带上。
    dispatcher.dispatch().await;
    // S-8 提醒（只记录、不修复）：`dispatch*()` 正常路径只在 `shutdown` 触发后才返回。
    // 若它**提前**返回，最常见的原因是同一 token 被另一个节点/进程同时 `getUpdates`
    // （Telegram 回 409 Conflict）。代码没有单实例栅栏，所以这里只能靠日志暴露：
    // 排查「Bot 静默不响应」时看这条。
    warn!(
        "S-8: @{uname} 的 dispatch 已返回（正常只在 shutdown 后出现）——若服务仍在运行，检查是否有另一个进程/节点用同一 token 在 getUpdates（Telegram 回 409 Conflict）"
    );
}

/// 克隆成功回执 + 使用规则推送（手动转发 Token 与 Telegram Managed Bots 快捷创建共用唯一实现）。
pub(super) async fn send_clone_success(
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
///
/// `ev.user` = 创建者，`ev.bot` = 被托管 Bot（`username` 必有：Bot 必有用户名）。
pub(super) async fn handle_managed_bot_update(
    bot: TgBot,
    ev: teloxide::types::ManagedBotUpdated,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    if ctx.owner_tg_uid.is_some() {
        return Ok(());
    }
    let creator_uid = ev.user.id.0 as i64;
    let bot_id = ev.bot.id.0 as i64;
    let bot_username = ev
        .bot
        .username
        .clone()
        .unwrap_or_default()
        .trim()
        .trim_start_matches('@')
        .to_string();
    if creator_uid <= 0 || bot_id <= 0 || bot_username.is_empty() {
        return Ok(());
    }
    let chat_id = teloxide::types::ChatId(creator_uid);
    let token = match crate::managed_bots::fetch_managed_bot_token(&ctx.endpoint.token, bot_id).await
    {
        Ok(token) => token,
        Err(e) => {
            warn!("managed bot @{bot_username} token fetch failed: {e}");
            let _ = bot
                .send_message(
                    chat_id,
                    format!(
                        "❌ 机器人 @{bot_username} 创建成功，但平台获取 Token 失败：{e}
请改用手动方式：把 @BotFather 的 Token 消息转发给我。"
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
        Some(creator_uid),
        &system_usernames,
        Some(&ctx.endpoint.username),
    )
    .await
    {
        Ok(inst) => {
            let _ = send_clone_success(&bot, &ctx, chat_id, creator_uid, &token, &inst).await;
        }
        Err(e) => {
            warn!("managed bot @{bot_username} bind failed: {e}");
            let _ = bot
                .send_message(
                    chat_id,
                    format!("❌ 机器人 @{bot_username} 绑定失败：{e}"),
                )
                .await;
        }
    }
    Ok(())
}
