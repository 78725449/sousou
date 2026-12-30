//! 新引擎的运行期接线（docs/command-subject-contract.md §11 步骤 6 前的地基、§7）。
//!
//! 这里只做「把一条斜杠命令交给新引擎」的最小闭环：
//!   Telegram `/xxx` → `FlowEngine`（按 scope 查命令）→ `FlowSessionStore`（开 run）
//!   → `flows::runner`（跑 flow / 推进 / 调端口）→ `render`（屏幕）→ 发消息。
//!
//! **不负责**：`/start` 的启动编排（`entry/start_flow.rs`）、回调（`callbacks.rs`）。
//! 旧运行时（`menu/` 页面树、`PendingActionSessions`）在步骤 6 才一次性删除；
//! 在那之前本模块是「并行入口」：只有注册表里查得到的命令才走新引擎。

use std::collections::BTreeMap;

use teloxide::prelude::*;
use teloxide::types::{Chat, ParseMode};
use tokio::sync::OnceCell;

use crate::commands::registry;
use crate::context::BotRuntimeContext;
use crate::flows::engine::{step_outcome, FlowEngine};
use crate::flows::{advance_after_input, apply_run, merged_inputs, run_first, FlowRun};
use crate::handlers::BotRuntimeContext as Ctx;
use crate::handlers::TgBot;
use crate::ports::PortCtx;
use crate::render::{screen_buttons, Screen};
use crate::session::FlowSessionStore;
use sousou_core::flow::{CommandFlowStore, EntryScope, FlowOutcome, FlowStep};

static ENGINE: OnceCell<FlowEngine> = OnceCell::const_new();

/// 注册表引擎（进程内单例）。构造失败（flow 骨架非法）→ 启动期就炸。
fn engine() -> &'static FlowEngine {
    // `registry::engine()` 已含「flow 必须存在」的启动期校验；这里缓存成静态。
    match ENGINE.get() {
        Some(e) => e,
        None => {
            let e = registry::engine().expect("flow 注册表必须能构建（§6 约束 1）");
            let _ = ENGINE.set(e);
            ENGINE.get().expect("刚 set 过")
        }
    }
}

/// 该 scope 下此命令名是否由新引擎接管。
pub fn handles(scope: EntryScope, name: &str) -> bool {
    engine().resolve_in_scope(scope, name).is_some()
}

/// 从 `chat` 判 scope：私聊 → `Bot`；群/频道 → `Group`（频道另判，见调用方）。
fn scope_for_chat(chat: &Chat) -> EntryScope {
    if chat.is_private() {
        EntryScope::Bot
    } else if chat.is_channel() {
        EntryScope::Channel
    } else {
        EntryScope::Group
    }
}

/// 一条斜杠命令 → 新引擎跑起来。
///
/// 返回 `Ok(true)` = 新引擎接管了（别走旧路径）；`Ok(false)` = 不归新引擎
/// （命令不在新注册表里，或 scope 不匹配）→ 调用方回落到旧分发。
///
/// 一次命令 = 一条 session（§13.2）：开头 `start`，每步 `update`。
/// `Show` 直接发屏；`Call` 调真端口（`handlers::action_ports`）直到 `Done` 或
/// 落在 `Ask` / `Choose`（等用户下一条输入，见 `try_advance_with_input`）。
pub async fn try_handle_command(
    bot: &TgBot,
    ctx: &Ctx,
    msg: &Message,
    uid: i64,
    name: &str,
) -> Result<bool, teloxide::RequestError> {
    let scope = scope_for_chat(&msg.chat);
    let mctx = MessageCtx::from_message(msg, Some(name));
    run_command_with(
        bot,
        ctx,
        CommandCall {
            chat_id: msg.chat.id,
            scope,
            is_group: msg.chat.is_group(),
            uid,
            name,
            mctx,
        },
    )
    .await
}

/// 在指定 chat/scope 里跑一条命令（`c:` 回调与 `/xxx` 共用）。
pub async fn run_command(
    bot: &TgBot,
    ctx: &Ctx,
    chat_id: ChatId,
    scope: EntryScope,
    is_group: bool,
    uid: i64,
    name: &str,
) -> Result<bool, teloxide::RequestError> {
    run_command_with(
        bot,
        ctx,
        CommandCall { chat_id, scope, is_group, uid, name, mctx: MessageCtx::default() },
    )
    .await
}

/// 一次命令调用的全部入参（§5.3 T4：8 个位置参数收 struct，不写 `#[allow]`）。
struct CommandCall<'a> {
    chat_id: ChatId,
    scope: EntryScope,
    is_group: bool,
    uid: i64,
    name: &'a str,
    mctx: MessageCtx,
}

/// 同 [`run_command`]，额外带本次调用的消息上下文（`/xxx` 那条消息的 id/回复/参数）。
async fn run_command_with(
    bot: &TgBot,
    ctx: &Ctx,
    call: CommandCall<'_>,
) -> Result<bool, teloxide::RequestError> {
    let CommandCall { chat_id, scope, is_group, uid, name, mctx } = call;
    if !handles(scope, name) {
        return Ok(false);
    }
    let Some(spec) = engine().resolve_in_scope(scope, name) else {
        return Ok(false);
    };
    // 别名路由到正名（`/s` → `search`），后面的 flow 查找与 session.command 都用正名。
    let name = spec.name.clone();
    if is_group && spec.admin_only {
        // 管理员判定沿用旧实现（`is_chat_admin`），不在新引擎重复实现。
        if !crate::handlers::is_chat_admin(bot, chat_id, uid).await {
            bot.send_message(chat_id, "🔒 只有群主或管理员可以使用该命令。").await?;
            return Ok(true);
        }
    }
    if engine().flow_for_command_in_scope(scope, &name).is_none() {
        return Ok(false);
    }

    let store = session_store(ctx);
    // 菜单 id 走唯一解析链（`pinned_menu_id` 是预览/dev 的覆盖值；生产是 None）。
    // 2026-12-31 修：之前写死 `pinned.unwrap_or(0)` → 生产 menu_id 恒 0 →
    // `copy_override` / `nav_button` 全都查不到（覆盖不生效、主页没按钮）。
    let menu_id = menu_id_for(ctx).await;
    let mut session = match store.start(menu_id, 0, uid, chat_id.0, &name).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("flow session start failed: {e}");
            return Ok(false);
        }
    };

    let Some(run) = run_first(engine(), &name) else {
        return Ok(false);
    };
    apply_run(&mut session, &run);
    let _ = store.update(&session).await;
    drive(bot, ctx, chat_id, &store, &mut session, run, &mctx).await?;
    Ok(true)
}

/// 按钮 `c:<command>` 回调：点按钮 = 触发那条命令的流程（§2）。
///
/// scope 判定：chat 是私聊 → `Bot`；群/频道用 `bot.get_chat` 的 `is_channel` 分。
pub async fn handle_command_callback(
    bot: &TgBot,
    ctx: &Ctx,
    chat_id: ChatId,
    uid: i64,
    command: &str,
) -> Result<bool, teloxide::RequestError> {
    let scope = if chat_id.0 > 0 {
        EntryScope::Bot
    } else if let Ok(chat) = bot.get_chat(chat_id).await {
        if chat.is_channel() { EntryScope::Channel } else { EntryScope::Group }
    } else {
        EntryScope::Group
    };
    let is_group = chat_id.0 < 0;
    run_command(bot, ctx, chat_id, scope, is_group, uid, command).await
}

/// 按钮 `o:<option_id>` 回调：`Choose` 步的选项被点了 → 把它当作这一步的答案。
///
/// 只有当该用户在这个 chat 里有一条停在 `Choose` 的 active session 才吃；
/// 否则返回 `Ok(false)`（调用方回「按钮已失效」）。
pub async fn handle_choice_callback(
    bot: &TgBot,
    ctx: &Ctx,
    chat_id: ChatId,
    uid: i64,
    option_id: &str,
) -> Result<bool, teloxide::RequestError> {
    let store = session_store(ctx);
    let Some(mut session) = store.active(uid, chat_id.0).await.ok().flatten() else {
        return Ok(false);
    };
    let Some(FlowOutcome::Choose { .. }) = outcome_of(&session.command, &session.step_id) else {
        return Ok(false);
    };
    let step_id = session.step_id.clone();
    let input = serde_json::Value::from(option_id.to_string());
    let Some(run) = advance(&mut session, &step_id, input) else {
        return Ok(false);
    };
    apply_run(&mut session, &run);
    let _ = store.update(&session).await;
    let mctx = MessageCtx::default();
    drive(bot, ctx, chat_id, &store, &mut session, run, &mctx).await?;
    Ok(true)
}

/// 从当前 outcome 继续推进：`Show` 发屏；`Call` 调端口再推进；
/// 落在 `Ask` / `Choose` 就停下等输入；`Done` 收尾。
async fn drive(
    bot: &TgBot,
    ctx: &Ctx,
    chat_id: ChatId,
    store: &FlowSessionStore,
    session: &mut sousou_core::flow::store::FlowSession,
    mut run: FlowRun,
    mctx: &MessageCtx,
) -> Result<(), teloxide::RequestError> {
    let command = session.command.clone();
    // 编排覆盖（`copy_override`）：每个请求按菜单读一次（§3 话术：默认在代码、编排只写覆盖）。
    let overrides = copy_overrides_for(ctx, session.menu_id).await;
    // 端口注册表：每个请求构造一次（把 ctx 与 bot 绑进去）。
    let ports = crate::handlers::action_ports::registry_ports(
        std::sync::Arc::new(ctx.clone()),
        bot.clone(),
    );
    // 上一次 `Call` 已经把结果发出去 → 收尾的 `Done` 不再重复发「完成」文案。
    let mut sent_by_call = false;
    loop {
        match &run.outcome {
            FlowOutcome::Done => {
                if !sent_by_call {
                    let screen = screen_for_run(ctx, &command, &run, &overrides);
                    if !screen.text.trim().is_empty() {
                        send_screen(bot, chat_id, screen).await?;
                    }
                }
                return Ok(());
            }
            FlowOutcome::Ask { .. } | FlowOutcome::Choose { .. } => {
                let screen = screen_for_run(ctx, &command, &run, &overrides);
                send_screen(bot, chat_id, screen).await?;
                return Ok(());
            }
            FlowOutcome::Show { .. } => {
                let screen = screen_for_run(ctx, &command, &run, &overrides);
                send_screen(bot, chat_id, screen).await?;
                // Show 之后继续（下一步可能还是 Show / Call）。
                let Some(next) = next_after_show(&command, &run.step_id) else {
                    return Ok(());
                };
                run = next;
                apply_run(session, &run);
                let _ = store.update(session).await;
            }
            FlowOutcome::Call { .. } => {
                let inputs = call_inputs_of(session);
                let pctx = port_ctx_with(session, mctx);
                let Some((next_run, result)) =
                    crate::flows::call_port(engine(), &ports, &pctx, &command, &run.step_id, &inputs)
                        .await
                else {
                    // 端口缺失 → 告诉用户这条命令还没接上端口。
                    bot.send_message(chat_id, "⚠️ 该操作暂时不可用（端口未注册）。").await?;
                    return Ok(());
                };
                if result.failed {
                    bot.send_message(chat_id, "⚠️ 操作失败，请稍后重试。").await?;
                } else {
                    // `Call` 的结果要真的发出去（2026-12-30 修：此前 `result` 被丢弃，
                    // 命令只显示「正在查询…」/「完成」）。优先整屏 `PageView`（含按钮行），
                    // 否则退回 notice / text 这些拍平后的 data 字段。
                    sent_by_call = send_port_result(bot, chat_id, &result).await?;
                }
                run = next_run;
                apply_run(session, &run);
                let _ = store.update(session).await;
            }
            FlowOutcome::Refresh { .. } => return Ok(()),
        }
    }
}

/// `Show` 之后的那一步（按 flow 的 next）。
fn next_after_show(command: &str, step_id: &str) -> Option<FlowRun> {
    let flow = engine().flow_for_command(command)?;
    let idx = flow.steps.iter().position(|s| s.id() == step_id)?;
    let next = match &flow.steps[idx] {
        FlowStep::Show(s) => s.next.clone().or_else(|| flow.steps.get(idx + 1).map(|s| s.id().to_string())),
        _ => return None,
    }?;
    let outcome = engine().outcome_of_step(command, &next)?;
    let finished = matches!(outcome, FlowOutcome::Done) || engine().next_step_id(command, &next).is_none();
    Some(FlowRun { outcome, step_id: next, finished })
}

/// 用户下一条消息 → 推进当前 session（`Ask` / `Choose` 的答案）。
///
/// 返回 `Ok(true)` = 这条消息被 flow 会话吃了（别当普通消息处理）。
pub async fn try_advance_with_input(
    bot: &TgBot,
    ctx: &Ctx,
    msg: &Message,
    uid: i64,
    text: &str,
) -> Result<bool, teloxide::RequestError> {
    let store = session_store(ctx);
    let Some(mut session) = store.active(uid, msg.chat.id.0).await.ok().flatten() else {
        return Ok(false);
    };
    let outcome = match outcome_of(&session.command, &session.step_id) {
        Some(o) => o,
        None => return Ok(false),
    };
    if !matches!(outcome, FlowOutcome::Ask { .. } | FlowOutcome::Choose { .. }) {
        return Ok(false);
    }
    let input = serde_json::Value::from(text.trim());
    let step_id = session.step_id.clone();
    let Some(run) = advance(&mut session, &step_id, input) else {
        return Ok(false);
    };
    apply_run(&mut session, &run);
    let _ = store.update(&session).await;
    let mctx = MessageCtx::from_message(msg, None);
    drive(bot, ctx, msg.chat.id, &store, &mut session, run, &mctx).await?;
    Ok(true)
}

/// 会话存储：`ctx.engine.storage` 实现了 `CommandFlowStore`（超特征）。
fn session_store(ctx: &BotRuntimeContext) -> FlowSessionStore {
    let storage: std::sync::Arc<dyn CommandFlowStore> = ctx.engine.storage.clone();
    FlowSessionStore::new(storage)
}

/// 本菜单的 `copy_override` 行（读失败 → 空 = 用代码默认；§3「删掉全部覆盖，系统照常跑」）。
async fn copy_overrides_for(ctx: &Ctx, menu_id: i64) -> Vec<sousou_core::flow::CopyOverride> {
    if menu_id <= 0 {
        return Vec::new();
    }
    ctx.engine
        .storage
        .list_copy_overrides(menu_id)
        .await
        .unwrap_or_default()
}

/// 把一次 run 的 outcome 变成屏幕（文本 + 按钮）。
///
/// 文案优先级（§3）：`copy_override` 的 `step.<id>.prompt|title`（按 menu_id）> 代码默认
/// `CommandCopy`；两者都再经 `Brand::expand` 展开 `{品牌}` / `{频道}` 等占位符。
/// 按钮 label：`copy_override` 的 `button.<id>.label` > 代码默认。
fn screen_for_run(
    ctx: &Ctx,
    command: &str,
    run: &FlowRun,
    overrides: &[sousou_core::flow::CopyOverride],
) -> Screen {
    let copy = engine().copy_for(command);
    let step_copy = copy.and_then(|c| c.steps.get(&run.step_id));
    let base = step_copy
        .map(|s| {
            if s.prompt.trim().is_empty() {
                s.title.clone()
            } else {
                s.prompt.clone()
            }
        })
        .unwrap_or_default();
    let text = crate::handlers::flow_overrides::step_text(overrides, &run.step_id, &base);
    let text = ctx.brand.expand(text);
    let mut buttons = Vec::new();
    if let Some(flow) = engine().flow_for_command(command) {
        match flow.steps.iter().find(|s| s.id() == run.step_id) {
            // Show：骨架按钮（§2：只指向命令/外链）。
            Some(FlowStep::Show(show)) => {
                for b in &show.buttons {
                    buttons.push(crate::render::ScreenButton {
                        id: b.id.clone(),
                        label: ctx.brand.expand(crate::handlers::flow_overrides::button_label(
                            overrides, &b.id, &b.label,
                        )),
                        binding: b.binding.clone(),
                        choice: None,
                    });
                }
            }
            // Choose：每个选项一个按钮（回调 `o:<option_id>`，点了就是这一步的答案）。
            Some(FlowStep::Choose(choose)) => {
                for o in &choose.options {
                    buttons.push(crate::render::ScreenButton {
                        id: o.id.clone(),
                        label: ctx.brand.expand(crate::handlers::flow_overrides::button_label(
                            overrides, &o.id, &o.label,
                        )),
                        binding: sousou_core::flow::ButtonBinding::Command { command: String::new() },
                        choice: Some(o.id.clone()),
                    });
                }
            }
            _ => {}
        }
    }
    Screen { text, buttons }
}

/// 发屏幕（`render` 是唯一碰 Telegram 消息/键盘的地方）。
async fn send_screen(
    bot: &TgBot,
    chat_id: ChatId,
    screen: Screen,
) -> Result<(), teloxide::RequestError> {
    let kb = screen_buttons(&screen);
    let mut req = bot.send_message(chat_id, screen.text).parse_mode(ParseMode::Html);
    if let Some(kb) = kb {
        req = req.reply_markup(kb);
    }
    req.await?;
    Ok(())
}

/// 把 `Call` 的结果发出去（中性 → Telegram 的唯一出口在 `render`）。
///
/// 优先级：整屏 `PageView`（`ActionOutcome::Page` / `NoticeThenPage`）> `notice` > `text`。
/// 都没有 → 什么也不发（`Ack` / 纯数据动作由下一步 `Done` 的文案收尾）。
async fn send_port_result(
    bot: &TgBot,
    chat_id: ChatId,
    result: &crate::ports::PortResult,
) -> Result<bool, teloxide::RequestError> {
    let mut sent = false;
    if let Some(notice) = result.data.get("notice").and_then(|v| v.as_str()) {
        bot.send_message(chat_id, notice).parse_mode(ParseMode::Html).await?;
        sent = true;
    }
    if let Some(page) = result.screen.clone() {
        let (text, kb) = crate::render_frame::page_parts_from_view(page);
        bot.send_message(chat_id, text)
            .parse_mode(ParseMode::Html)
            .reply_markup(kb)
            .await?;
        return Ok(true);
    }
    if !sent {
        if let Some(text) = result.data.get("text").and_then(|v| v.as_str()) {
            bot.send_message(chat_id, text).parse_mode(ParseMode::Html).await?;
            sent = true;
        }
    }
    // `Data { rows }`（`/rank` `/hotkeys` `/key` 的查询结果）：渲染成文本发出去。
    if !sent {
        if let Some(rows) = result.data.get("rows").and_then(|v| v.as_array()) {
            let parsed: Vec<std::collections::BTreeMap<String, serde_json::Value>> = rows
                .iter()
                .filter_map(|r| r.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()))
                .collect();
            let text = crate::render::data_rows_text(&parsed);
            if !text.trim().is_empty() {
                bot.send_message(chat_id, text).parse_mode(ParseMode::Html).await?;
                sent = true;
            }
        }
    }
    Ok(sent)
}

/// 一次 `Ask`/`Choose` 的输入 → 推进流程（供后续步骤接上「等下一条消息」）。
pub fn advance(
    session: &mut sousou_core::flow::store::FlowSession,
    step_id: &str,
    input: serde_json::Value,
) -> Option<FlowRun> {
    advance_after_input(engine(), session, step_id, input)
}

/// `Call` 步的入参（整条 session 摊平）。
pub fn call_inputs_of(session: &sousou_core::flow::store::FlowSession) -> BTreeMap<String, serde_json::Value> {
    merged_inputs(session)
}

/// 本次命令调用的**消息上下文**（从触发那条 Telegram `Message` 提的纯值）。
///
/// 它是 `PortCtx` 的一半（另一半是 session 的列）；由 `try_handle_command` /
/// `try_advance_with_input` 提一次、传给 `drive`，每次 `Call` 填进 `PortCtx`。
/// 只有数字/字符串，不含 Telegram 对象（§6 约束 2）。
#[derive(Debug, Clone, Default)]
pub struct MessageCtx {
    pub message_id: Option<i32>,
    pub reply_to_message_id: Option<i32>,
    pub reply_to_user_id: Option<i64>,
    pub display_name: String,
    pub command_args: String,
}

impl MessageCtx {
    /// 从一条 Telegram `Message` 提取（`name` = 斜杠命令名，用于切参数）。
    fn from_message(msg: &Message, name: Option<&str>) -> Self {
        let reply = msg.reply_to_message();
        Self {
            message_id: Some(msg.id.0),
            reply_to_message_id: reply.map(|m| m.id.0),
            reply_to_user_id: reply.and_then(|m| m.from.as_ref()).map(|u| u.id.0 as i64),
            display_name: crate::handlers::user_label(msg),
            command_args: name
                .and_then(|n| crate::handlers::command_args(msg.text().unwrap_or(""), &format!("/{n}")))
                .unwrap_or("")
                .to_string(),
        }
    }
}

/// `PortCtx`（从 session 派生，§13.2）+ 本次调用的消息上下文。
pub fn port_ctx_with(session: &sousou_core::flow::store::FlowSession, m: &MessageCtx) -> PortCtx {
    let mut c = PortCtx::from_session(session);
    c.message_id = m.message_id;
    c.reply_to_message_id = m.reply_to_message_id;
    c.reply_to_user_id = m.reply_to_user_id;
    c.display_name = m.display_name.clone();
    c.command_args = m.command_args.clone();
    c
}

/// `PortCtx`（从 session 派生，§13.2；不含消息上下文——测试/无消息场景用）。
pub fn port_ctx(session: &sousou_core::flow::store::FlowSession) -> PortCtx {
    PortCtx::from_session(session)
}

/// 该 step 的 outcome（供调用方判定是 Ask / Choose / Show / Call）。
pub fn outcome_of(command: &str, step_id: &str) -> Option<FlowOutcome> {
    let flow = engine().flow_for_command(command)?;
    let step = flow.steps.iter().find(|s| s.id() == step_id)?;
    Some(step_outcome(step))
}

// ---------------------------------------------------------------------------
// `/start` → start_flow（§5.1、§13.2.1）
// ---------------------------------------------------------------------------

/// 本 BOT 的菜单 id（复用唯一解析链：BOT → 绑定 → 菜单）。
async fn menu_id_for(ctx: &Ctx) -> i64 {
    if let Some(id) = ctx.pinned_menu_id {
        return id;
    }
    let res = sousou_core::menu::resolve::resolve_bot_menu_by_storage(
        ctx.engine.storage.as_ref(),
        &ctx.endpoint.username,
        &ctx.env_bot_usernames,
    )
    .await;
    res.menu.map(|m| m.id).unwrap_or(0)
}

/// 裸 `/start` 走启动编排：`entry(kind=start_flow)` 的有序列表
/// （`welcome` / `command(N)` / `home`）。没有编排 → 默认 `[home]`。
///
/// 带 payload 的深链（`?start=ref_123`）**不吃** start_flow（规则 4），
/// 由调用方在进这里之前就分流走。
pub async fn run_start_flow(
    bot: &TgBot,
    ctx: &Ctx,
    msg: &Message,
    uid: i64,
) -> Result<bool, teloxide::RequestError> {
    use crate::entry::{expand_start_flow, load_start_flow, plan_or_default};

    // start_flow 挂在「本 BOT 的菜单」上（品牌 = 菜单）。
    let menu_id = menu_id_for(ctx).await;
    let stored = load_start_flow(ctx.engine.storage.as_ref(), menu_id).await.ok().flatten();
    let plan = match plan_or_default(stored) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("start_flow 非法：{e}");
            return Ok(false);
        }
    };

    for action in expand_start_flow(&plan) {
        match action {
            crate::entry::StartAction::Welcome => {
                // 欢迎语：旧模型没有「默认欢迎文案」，`start_flow` 的 welcome 若没有
                // 占位文案就退回 `/start` 的提示语（`start_hint_text`，属品牌话术）。
                let text = crate::brand_resolve::start_hint_text(ctx).await;
                if text.trim().is_empty() {
                    continue;
                }
                bot.send_message(msg.chat.id, text).parse_mode(ParseMode::Html).await?;
            }
            crate::entry::StartAction::Command(name) => {
                // §5.1 规则 3：`command(N)` = 同一条 flow、同一套渲染。
                if handles(EntryScope::Bot, &name) {
                    try_handle_command(bot, ctx, msg, uid, &name).await?;
                }
            }
            crate::entry::StartAction::Home => {
                send_home(bot, ctx, msg.chat.id).await?;
            }
        }
    }
    Ok(true)
}

/// 主页：`nav_button(owner_kind = home)` 的单层按钮列表（§5.1）。
async fn send_home(
    bot: &TgBot,
    ctx: &Ctx,
    chat_id: ChatId,
) -> Result<(), teloxide::RequestError> {
    let screen = home_screen_for(ctx).await;
    send_screen(bot, chat_id, screen).await
}

/// 主页屏幕（`render::render_home` 的输入来自 `nav_button` 行）。
async fn home_screen_for(ctx: &Ctx) -> Screen {
    let menu_id = menu_id_for(ctx).await;
    let rows = ctx
        .engine
        .storage
        .list_nav_buttons(menu_id)
        .await
        .unwrap_or_default();
    crate::render::render_home(&rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::BotRuntimeContext as Ctx;
    use sousou_core::{BotEndpointConfig, BotProfileMode};
    use sousou_index::SearchEngine;

    /// 构造测试用 `Ctx`（memory storage，brand 名可指定）。
    async fn ctx_with_brand(name: &str) -> Ctx {
        let storage = std::sync::Arc::new(sousou_storage::MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        Ctx {
            endpoint: BotEndpointConfig {
                token: "t".into(),
                username: "test_bot".into(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
            },
            engine,
            group_prefixes: vec![],
            public_base_url: None,
            withdraw_min_cents: 0,
            payment: None,
            group_card_seen: std::sync::Arc::new(dashmap::DashMap::new()),
            bot_id: 0,
            brand: crate::brand::Brand { name: name.into(), ..Default::default() },
            owner_tg_uid: None,
            env_bot_usernames: Vec::new(),
            pinned_menu_id: None,
            preview: false,
        }
    }

    /// `screen_for_run`：`copy_override` 改 step.prompt / button.label → 覆盖生效 + `{品牌}` 展开。
    #[tokio::test]
    async fn screen_for_run_applies_step_and_button_overrides() {
        use sousou_core::flow::{CopyOverride, FlowOutcome};
        let ctx = ctx_with_brand("搜搜").await;
        let overrides = vec![
            CopyOverride {
                menu_id: 1,
                target_kind: "step".into(),
                target_id: "help".into(),
                field: "prompt".into(),
                value: "{品牌} 帮助（覆盖版）".into(),
            },
            CopyOverride {
                menu_id: 1,
                target_kind: "button".into(),
                target_id: "btn1".into(),
                field: "label".into(),
                value: "按钮新名".into(),
            },
        ];
        let run = FlowRun {
            outcome: FlowOutcome::Show { step_id: "help".into() },
            step_id: "help".into(),
            finished: false,
        };
        let screen = screen_for_run(&ctx, "help", &run, &overrides);
        assert_eq!(screen.text, "搜搜 帮助（覆盖版）");
    }

    /// `screen_for_run` 无覆盖时用代码默认并把 `{品牌}` 展开成真实品牌名。
    #[tokio::test]
    async fn screen_for_run_defaults_expand_brand() {
        use sousou_core::flow::FlowOutcome;
        let ctx = ctx_with_brand("搜搜").await;
        let run = FlowRun {
            outcome: FlowOutcome::Show { step_id: "help".into() },
            step_id: "help".into(),
            finished: false,
        };
        let screen = screen_for_run(&ctx, "help", &run, &[]);
        assert!(screen.text.contains("搜搜"), "brand expanded: {}", screen.text);
        assert!(!screen.text.contains("{品牌}"), "placeholder gone: {}", screen.text);
    }
}
