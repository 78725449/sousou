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
/// 落在 `Ask` / `Choose`（等用户下一条输入，见 `advance_with_input`）。
pub async fn try_handle_command(
    bot: &TgBot,
    ctx: &Ctx,
    msg: &Message,
    uid: i64,
    name: &str,
) -> Result<bool, teloxide::RequestError> {
    let scope = scope_for_chat(&msg.chat);
    if !handles(scope, name) {
        return Ok(false);
    }
    let Some(spec) = engine().resolve_in_scope(scope, name) else {
        return Ok(false);
    };
    // 别名路由到正名（`/s` → `search`），后面的 flow 查找与 session.command 都用正名。
    let name = spec.name.clone();
    if msg.chat.is_group() && spec.admin_only {
        // 管理员判定沿用旧实现（`is_chat_admin`），不在新引擎重复实现。
        if !crate::handlers::is_chat_admin(bot, msg.chat.id, uid).await {
            bot.send_message(msg.chat.id, "🔒 只有群主或管理员可以使用该命令。").await?;
            return Ok(true);
        }
    }
    if engine().flow_for_command_in_scope(scope, &name).is_none() {
        return Ok(false);
    }

    let store = session_store(ctx);
    let menu_id = ctx.pinned_menu_id.unwrap_or(0);
    let mut session = match store.start(menu_id, 0, uid, msg.chat.id.0, &name).await {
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
    drive(bot, ctx, msg.chat.id, &store, &mut session, run).await?;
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
) -> Result<(), teloxide::RequestError> {
    let command = session.command.clone();
    // 端口注册表：每个请求构造一次（把 ctx 与 bot 绑进去）。
    let ports = crate::handlers::action_ports::registry_ports(
        std::sync::Arc::new(ctx.clone()),
        bot.clone(),
    );
    loop {
        match &run.outcome {
            FlowOutcome::Done => {
                let screen = screen_for_run(&command, &run);
                if !screen.text.trim().is_empty() {
                    send_screen(bot, chat_id, screen).await?;
                }
                return Ok(());
            }
            FlowOutcome::Ask { .. } | FlowOutcome::Choose { .. } => {
                let screen = screen_for_run(&command, &run);
                send_screen(bot, chat_id, screen).await?;
                return Ok(());
            }
            FlowOutcome::Show { .. } => {
                let screen = screen_for_run(&command, &run);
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
                let pctx = port_ctx(session);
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
    drive(bot, ctx, msg.chat.id, &store, &mut session, run).await?;
    Ok(true)
}

/// 会话存储：`ctx.engine.storage` 实现了 `CommandFlowStore`（超特征）。
fn session_store(ctx: &BotRuntimeContext) -> FlowSessionStore {
    let storage: std::sync::Arc<dyn CommandFlowStore> = ctx.engine.storage.clone();
    FlowSessionStore::new(storage)
}

/// 把一次 run 的 outcome 变成屏幕（文本 + 按钮）。
fn screen_for_run(command: &str, run: &FlowRun) -> Screen {
    let copy = engine().copy_for(command);
    let step_copy = copy.and_then(|c| c.steps.get(&run.step_id));
    let text = step_copy
        .map(|s| {
            if s.prompt.trim().is_empty() {
                s.title.clone()
            } else {
                s.prompt.clone()
            }
        })
        .unwrap_or_default();
    let mut buttons = Vec::new();
    // 该步若是 Show 且带骨架按钮，转成屏幕按钮（§2：只指向命令/外链）。
    if let Some(flow) = engine().flow_for_command(command) {
        if let Some(FlowStep::Show(show)) = flow.steps.iter().find(|s| s.id() == run.step_id) {
            for b in &show.buttons {
                buttons.push(crate::render::ScreenButton {
                    id: b.id.clone(),
                    label: b.label.clone(),
                    binding: b.binding.clone(),
                });
            }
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

/// `PortCtx`（从 session 派生，§13.2）。
pub fn port_ctx(session: &sousou_core::flow::store::FlowSession) -> PortCtx {
    PortCtx::from_session(session)
}

/// 该 step 的 outcome（供调用方判定是 Ask / Choose / Show / Call）。
pub fn outcome_of(command: &str, step_id: &str) -> Option<FlowOutcome> {
    let flow = engine().flow_for_command(command)?;
    let step = flow.steps.iter().find(|s| s.id() == step_id)?;
    Some(step_outcome(step))
}
