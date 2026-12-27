//! 通用出站任务执行器：搜索消息延迟删除等，后续欢迎清理/验证提醒/定时消息共用。

use crate::handlers::{BotRuntimeContext, TgBot};
use chrono::Utc;
use sousou_core::BotJob;
use sousou_index::SearchEngine;
use std::sync::Arc;
use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{ChatId, InlineKeyboardButton, InlineKeyboardMarkup, MessageId, ParseMode};
use tokio::sync::watch;
use tracing::{debug, warn};

/// 将延迟删除消息加入 `bot_jobs`（进程重启不丢，由 Bot 调度器按租约领取）。
pub async fn enqueue_delete_message(
    ctx: &BotRuntimeContext,
    chat_id: i64,
    message_id: i32,
    delay_secs: u32,
    search_task_id: Option<i64>,
) {
    if delay_secs == 0 || message_id <= 0 {
        return;
    }
    let job = BotJob {
        bot_username: ctx.endpoint.username.clone(),
        chat_id,
        job_kind: "delete_message".to_string(),
        dedupe_key: Some(format!("delete:{chat_id}:{message_id}")),
        search_task_id,
        payload: serde_json::json!({ "message_id": message_id }),
        run_at: Utc::now() + chrono::Duration::seconds(delay_secs as i64),
        ..Default::default()
    };
    if let Err(e) = ctx.engine.storage.enqueue_bot_job(&job).await {
        warn!("enqueue delete_message job failed: {e}");
    }
}

/// 订阅已售关键词名次时，登记一个到期的提醒任务（取消订阅后执行时自动跳过）。
pub async fn enqueue_keyword_rank_reminder(
    ctx: &dyn crate::context::CapabilityContext,
    owner_uid: i64,
    keyword: &str,
    rank: i32,
    inventory_key: &str,
    order_id: i64,
    expires_at: chrono::DateTime<Utc>,
) {
    let job = BotJob {
        bot_username: ctx.bot_username().to_string(),
        chat_id: owner_uid,
        job_kind: "keyword_rank_expiry_reminder".to_string(),
        dedupe_key: Some(format!(
            "kwrank-remind:{inventory_key}:{order_id}:{owner_uid}"
        )),
        payload: serde_json::json!({
            "keyword": keyword,
            "rank": rank,
            "inventory_key": inventory_key,
            "order_id": order_id,
        }),
        run_at: expires_at,
        ..Default::default()
    };
    if let Err(e) = ctx.engine().storage.enqueue_bot_job(&job).await {
        warn!("enqueue keyword_rank_expiry_reminder failed: {e}");
    }
}

/// 系统事件触发的主动推送：统一入 `bot_jobs`（`job_kind = "notify"`）。
///
/// - `template` 为 `notify::TEMPLATES` 的 key；`vars` 为动态变量 JSON；
/// - `dedupe_key` 必须是**事件身份**（如 `admission:12:approved`），保证同一事件只发一次；
/// - `buttons` 可选：`[[[文案, url], ...], ...]` 渲染为内联键盘行。
pub async fn enqueue_notify(
    storage: &dyn sousou_core::StorageRepository,
    bot_username: &str,
    uid: i64,
    template: &str,
    vars: serde_json::Value,
    dedupe_key: &str,
    buttons: Option<serde_json::Value>,
) {
    let event = sousou_core::notify::NotifyEvent::new(template, vars, dedupe_key)
        .with_buttons(buttons);
    if let Err(e) =
        sousou_core::notify::enqueue_notify_event(storage, bot_username, uid, &event).await
    {
        warn!("enqueue notify event failed: {e}");
    }
}

/// 每个 Bot 端点一个轻量调度循环；按租约领取到期任务，不在消息处理里 sleep。
pub fn spawn_worker(
    bot: TgBot,
    engine: Arc<SearchEngine>,
    bot_username: String,
    shutdown: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        worker_loop(bot, engine, bot_username, shutdown).await;
    });
}

/// S-5：`lease_owner` 必须能区分「哪个进程」在消费，多 notifier / 多节点共享同一
/// `bot_jobs` 队列时只写 `bot:{username}` 会让所有进程的租约身份相同，无法定位
/// 卡住的 worker。进程级后缀 = `SOUSOU_NODE_ROLES`（节点角色声明）+ 进程 id，
/// 同一进程内所有 worker 复用同一后缀（按 (bot_username, pid) 缓存，不每次领取重建）。
fn worker_owner(bot_username: &str) -> String {
    static NODE_SUFFIX: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let suffix = NODE_SUFFIX.get_or_init(|| {
        let roles = sousou_core::NodeRoleSet::from_env().describe().join(",");
        let roles = if roles.is_empty() { "all".to_string() } else { roles };
        format!("{roles}#{}", std::process::id())
    });
    format!("bot:{bot_username}:{suffix}")
}

async fn worker_loop(
    bot: TgBot,
    engine: Arc<SearchEngine>,
    bot_username: String,
    shutdown: watch::Receiver<bool>,
) {
    let owner = worker_owner(&bot_username);
    loop {
        if *shutdown.borrow() {
            break;
        }
        match engine
            .storage
            .claim_due_bot_jobs(&bot_username, &owner, 16, 60)
            .await
        {
            Ok(jobs) if !jobs.is_empty() => {
                for job in jobs {
                    execute_job(&bot, &engine, job, &owner).await;
                }
            }
            Ok(_) => {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            Err(e) => {
                warn!("claim bot jobs failed: {e}");
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            }
        }
    }
}

async fn execute_job(bot: &TgBot, engine: &Arc<SearchEngine>, job: BotJob, owner: &str) {
    let outcome: Result<(), String> = match job.job_kind.as_str() {
        "delete_message" => {
            let mid = job
                .payload
                .get("message_id")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if mid <= 0 {
                Err("delete_message payload missing message_id".to_string())
            } else {
                match bot
                    .delete_message(ChatId(job.chat_id), MessageId(mid as i32))
                    .await
                {
                    Ok(_) => Ok(()),
                    Err(e) => {
                        let text = e.to_string();
                        // 消息已经不存在或无法删除视为终态，避免无限重试。
                        if text.contains("message to delete not found")
                            || text.contains("message can't be deleted")
                            || text.contains("MESSAGE_ID_INVALID")
                        {
                            Ok(())
                        } else {
                            Err(text)
                        }
                    }
                }
            }
        }
        "notify" => {
            let template = job
                .payload
                .get("template")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if template.is_empty() {
                Err("notify payload missing template".to_string())
            } else {
                let brand =
                    sousou_core::brand::brand_for_bot(engine.storage.as_ref(), &job.bot_username).await;
                let overrides = crate::notify::load_overrides(engine.storage.as_ref()).await;
                let vars_json = job.payload.get("vars").cloned().unwrap_or(serde_json::json!({}));
                let vars = crate::notify::vars_from_json(&vars_json);
                let text = crate::notify::render(template, &brand, &vars, &overrides);
                let mut req = bot
                    .send_message(ChatId(job.chat_id), text)
                    .parse_mode(ParseMode::Html)
                    .disable_link_preview(true);
                if let Some(rows) = job.payload.get("buttons").and_then(|b| b.as_array()) {
                    let mut kb: Vec<Vec<InlineKeyboardButton>> = Vec::new();
                    for row in rows {
                        let mut line: Vec<InlineKeyboardButton> = Vec::new();
                        if let Some(cells) = row.as_array() {
                            for cell in cells {
                                let pair = cell.as_array();
                                let label = pair
                                    .and_then(|p| p.first())
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let url = pair
                                    .and_then(|p| p.get(1))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                if !label.is_empty() && !url.is_empty() {
                                    line.push(InlineKeyboardButton::url(
                                        label.to_string(),
                                        url.parse().unwrap_or_else(|_| "https://t.me".parse().unwrap()),
                                    ));
                                }
                            }
                        }
                        if !line.is_empty() {
                            kb.push(line);
                        }
                    }
                    if !kb.is_empty() {
                        req = req.reply_markup(InlineKeyboardMarkup::new(kb));
                    }
                }
                match req.await {
                    Ok(_) => Ok(()),
                    Err(e) => {
                        let text = e.to_string();
                        // 终态错误：用户拉黑机器人 / 会话不存在 / 用户注销 —— 重试没有意义，按完成处理。
                        if text.contains("bot was blocked by the user")
                            || text.contains("chat not found")
                            || text.contains("user is deactivated")
                            || text.contains("PEER_ID_INVALID")
                            || text.contains("CHAT_WRITE_FORBIDDEN")
                        {
                            debug!("notify job #{} terminal: {text}", job.id);
                            Ok(())
                        } else {
                            Err(text)
                        }
                    }
                }
            }
        }
        "keyword_rank_expiry_reminder" => {
            let key = job
                .payload
                .get("inventory_key")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let still_subscribed = engine
                .storage
                .list_ad_inventory_reminders(job.chat_id)
                .await
                .unwrap_or_default()
                .iter()
                .any(|k| k == key);
            if !still_subscribed || key.is_empty() {
                Ok(())
            } else {
                let keyword = job
                    .payload
                    .get("keyword")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let rank = job
                    .payload
                    .get("rank")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if keyword.is_empty() || rank <= 0 {
                    Err("keyword_rank_expiry_reminder payload invalid".to_string())
                } else {
                    let token = crate::view_support::query_token(&keyword);
                    let _ = engine.storage.put_query_token(&token, &keyword).await;
                    let brand =
                        sousou_core::brand::brand_for_bot(engine.storage.as_ref(), &job.bot_username).await;
                    let overrides = crate::notify::load_overrides(engine.storage.as_ref()).await;
                    let mut vars: std::collections::BTreeMap<&'static str, String> = std::collections::BTreeMap::new();
                    vars.insert("关键词", crate::view_support::html_escape(&keyword));
                    vars.insert("名次", rank.to_string());
                    let text = crate::notify::render("keyword_rank_expiry", &brand, &vars, &overrides);
                    let kb = InlineKeyboardMarkup::new(vec![vec![InlineKeyboardButton::callback(
                        "查看名次与价格",
                        format!("a:ads.keyword.view:keyword_token={token}"),
                    )]]);
                    bot.send_message(ChatId(job.chat_id), text)
                        .parse_mode(ParseMode::Html)
                        .disable_link_preview(true)
                        .reply_markup(kb)
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                }
            }
        }
        other => Err(format!("unknown bot job kind: {other}")),
    };

    match outcome {
        Ok(()) => {
            debug!("bot job #{} done ({})", job.id, job.job_kind);
            let _ = engine.storage.finish_bot_job(job.id, owner, "done", "").await;
        }
        Err(e) => {
            if job.attempts < 3 {
                let delay = 5 * job.attempts.max(1) as i64;
                warn!("bot job #{} failed (attempt {}), retry in {}s: {e}", job.id, job.attempts, delay);
                let _ = engine.storage.retry_bot_job(job.id, owner, delay).await;
            } else {
                warn!("bot job #{} permanently failed: {e}", job.id);
                let _ = engine.storage.finish_bot_job(job.id, owner, "failed", &e).await;
            }
        }
    }
}
