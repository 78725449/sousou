//! 通用出站任务执行器：搜索消息延迟删除等，后续欢迎清理/验证提醒/定时消息共用。

use crate::handlers::{BotRuntimeContext, TgBot};
use chrono::Utc;
use sousou_core::BotJob;
use sousou_index::SearchEngine;
use std::sync::Arc;
use teloxide::prelude::*;
use teloxide::types::{ChatId, MessageId};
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

async fn worker_loop(
    bot: TgBot,
    engine: Arc<SearchEngine>,
    bot_username: String,
    shutdown: watch::Receiver<bool>,
) {
    let owner = format!("bot:{bot_username}");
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
                    execute_job(&bot, &engine, job).await;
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

async fn execute_job(bot: &TgBot, engine: &Arc<SearchEngine>, job: BotJob) {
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
        other => Err(format!("unknown bot job kind: {other}")),
    };

    match outcome {
        Ok(()) => {
            debug!("bot job #{} done ({})", job.id, job.job_kind);
            let _ = engine.storage.finish_bot_job(job.id, "done", "").await;
        }
        Err(e) => {
            if job.attempts < 3 {
                let delay = 5 * job.attempts.max(1) as i64;
                warn!("bot job #{} failed (attempt {}), retry in {}s: {e}", job.id, job.attempts, delay);
                let _ = engine.storage.retry_bot_job(job.id, delay).await;
            } else {
                warn!("bot job #{} permanently failed: {e}", job.id);
                let _ = engine.storage.finish_bot_job(job.id, "failed", &e).await;
            }
        }
    }
}
