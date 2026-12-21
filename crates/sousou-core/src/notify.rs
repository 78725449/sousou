use crate::{BotJob, Result, StorageRepository};

/// 解析系统通知发送 Bot：优先显式指定，否则取最早启用的系统级 DB BOT。
pub async fn system_notify_bot(
    storage: &dyn StorageRepository,
    preferred: Option<&str>,
) -> Option<String> {
    if let Some(bot) = preferred.map(str::trim).filter(|b| !b.is_empty()) {
        return Some(bot.trim_start_matches('@').to_string());
    }
    let mut instances = storage.list_bot_instances().await.unwrap_or_default();
    instances.retain(|i| i.is_active && i.owner_tg_uid.is_none());
    instances.sort_by_key(|i| i.created_at);
    instances.first().map(|i| i.bot_username.clone())
}

/// 主动推送统一入口：写入 `bot_jobs(job_kind = "notify")`，由 Bot 调度器按租约发送。
pub async fn enqueue_notify_job(
    storage: &dyn StorageRepository,
    bot_username: &str,
    uid: i64,
    template: &str,
    vars: serde_json::Value,
    dedupe_key: &str,
    buttons: Option<serde_json::Value>,
) -> Result<()> {
    if uid <= 0 || bot_username.trim().is_empty() {
        return Ok(());
    }
    let mut payload = serde_json::json!({ "template": template, "vars": vars });
    if let Some(b) = buttons {
        payload["buttons"] = b;
    }
    let job = BotJob {
        bot_username: bot_username.trim().trim_start_matches('@').to_string(),
        chat_id: uid,
        job_kind: "notify".to_string(),
        dedupe_key: Some(dedupe_key.to_string()),
        payload,
        run_at: chrono::Utc::now(),
        ..Default::default()
    };
    storage.enqueue_bot_job(&job).await.map(|_| ())
}
