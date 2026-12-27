//! 通知策略与事件：`NotifyClass` / `NotifyPolicy` / `NotifyEvent` 及入队入口。

use crate::{BotJob, Result, StorageRepository};
use chrono::{DateTime, Duration, TimeZone, Timelike, Utc};

/// 通知类别：决定资格链是否尊重退订、静默时段与频控。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyClass {
    /// 账号 / 交易 / 审核等关键通知：始终送达，只做事件身份去重。
    Transactional,
    /// 每日日报：必须显式订阅，遵守非关键通知总开关、频控与静默时段。
    Digest,
    /// 营销 / 推荐类主动推送：遵守非关键通知总开关、频控与静默时段。
    Marketing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotifyPolicy {
    pub class: NotifyClass,
    pub respect_opt_out: bool,
    /// 北京时间静默开始小时（含）；None 表示不启用静默。
    pub quiet_start_hour: Option<u8>,
    /// 北京时间静默结束小时（不含），到点后延后到该小时。
    pub quiet_end_hour: Option<u8>,
    /// 每个北京时间自然日最多入队条数（按模板统计）。
    pub daily_cap: Option<usize>,
    /// 同一用户同一模板的最小入队间隔（秒）。
    pub min_interval_secs: Option<u64>,
}

impl NotifyPolicy {
    pub const fn transactional() -> Self {
        Self {
            class: NotifyClass::Transactional,
            respect_opt_out: false,
            quiet_start_hour: None,
            quiet_end_hour: None,
            daily_cap: None,
            min_interval_secs: None,
        }
    }

    pub const fn digest() -> Self {
        Self {
            class: NotifyClass::Digest,
            respect_opt_out: true,
            quiet_start_hour: Some(23),
            quiet_end_hour: Some(9),
            daily_cap: Some(1),
            min_interval_secs: Some(20 * 3600),
        }
    }

    pub const fn marketing() -> Self {
        Self {
            class: NotifyClass::Marketing,
            respect_opt_out: true,
            quiet_start_hour: Some(23),
            quiet_end_hour: Some(9),
            daily_cap: Some(3),
            min_interval_secs: Some(4 * 3600),
        }
    }
}

/// 已知通知模板的资格策略；新增营销/日报模板必须在这里显式登记。
pub const NOTIFY_POLICIES: &[(&str, NotifyPolicy)] = &[
    ("daily_digest", NotifyPolicy::digest()),
    ("admission_approved", NotifyPolicy::transactional()),
    ("admission_rejected", NotifyPolicy::transactional()),
    ("collector_stopped", NotifyPolicy::transactional()),
    ("user_banned", NotifyPolicy::transactional()),
    ("user_unbanned", NotifyPolicy::transactional()),
    ("withdrawal_paid", NotifyPolicy::transactional()),
    ("withdrawal_rejected", NotifyPolicy::transactional()),
    ("sub_bot_drift", NotifyPolicy::transactional()),
    ("keyword_rank_expiry", NotifyPolicy::transactional()),
];

pub fn has_explicit_policy(template: &str) -> bool {
    NOTIFY_POLICIES.iter().any(|(key, _)| *key == template)
}

/// 未登记的模板默认按关键通知处理，避免漏送；日报 / 营销必须在 NOTIFY_POLICIES 显式登记。
pub fn policy_for_template(template: &str) -> NotifyPolicy {
    NOTIFY_POLICIES
        .iter()
        .find(|(key, _)| *key == template)
        .map(|(_, policy)| *policy)
        .unwrap_or_else(NotifyPolicy::transactional)
}

/// 调用方只构造事件：模板 key、模板变量、事件身份（dedupe_key）与可选按钮。
#[derive(Debug, Clone)]
pub struct NotifyEvent {
    pub template: String,
    pub vars: serde_json::Value,
    pub dedupe_key: String,
    pub buttons: Option<serde_json::Value>,
}

impl NotifyEvent {
    pub fn new(
        template: impl Into<String>,
        vars: serde_json::Value,
        dedupe_key: impl Into<String>,
    ) -> Self {
        Self {
            template: template.into(),
            vars,
            dedupe_key: dedupe_key.into(),
            buttons: None,
        }
    }

    pub fn with_buttons(mut self, buttons: Option<serde_json::Value>) -> Self {
        self.buttons = buttons;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifySuppression {
    /// uid / Bot / 模板无效。
    Invalid,
    /// 用户关闭了非关键通知，或未订阅日报。
    OptedOut,
    /// 同一事件身份已入队。
    Duplicate,
    /// 超过当日上限或最小间隔。
    FrequencyCap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyDecision {
    Queued {
        job_id: i64,
        run_at: DateTime<Utc>,
        /// 因静默时段被延后到次日早晨。
        deferred_for_quiet_hours: bool,
    },
    Suppressed(NotifySuppression),
}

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

/// 统一通知资格链：事件 → 偏好 / 去重 / 频控 / 静默 → bot_jobs。
/// 模板渲染仍在唯一发送 worker 里用现有可编辑模板完成；这里只持久化模板 key 与变量。
pub async fn enqueue_notify_event(
    storage: &dyn StorageRepository,
    bot_username: &str,
    uid: i64,
    event: &NotifyEvent,
) -> Result<NotifyDecision> {
    enqueue_notify_event_at(storage, bot_username, uid, event, Utc::now()).await
}

pub async fn enqueue_notify_event_at(
    storage: &dyn StorageRepository,
    bot_username: &str,
    uid: i64,
    event: &NotifyEvent,
    now: DateTime<Utc>,
) -> Result<NotifyDecision> {
    let bot = bot_username.trim().trim_start_matches('@');
    let template = event.template.trim();
    if uid <= 0 || bot.is_empty() || template.is_empty() {
        return Ok(NotifyDecision::Suppressed(NotifySuppression::Invalid));
    }

    let policy = policy_for_template(template);
    if policy.respect_opt_out {
        let pref = storage.get_user_preference(uid).await.ok().flatten();
        let enabled = pref.as_ref().map(|p| p.notifications_enabled).unwrap_or(true);
        if !enabled {
            return Ok(NotifyDecision::Suppressed(NotifySuppression::OptedOut));
        }
        if policy.class == NotifyClass::Digest {
            let subscribed = pref.as_ref().map(|p| p.digest_subscribed).unwrap_or(false);
            if !subscribed {
                return Ok(NotifyDecision::Suppressed(NotifySuppression::OptedOut));
            }
        }
    }

    let dedupe = event.dedupe_key.trim();
    if !dedupe.is_empty()
        && storage
            .bot_job_exists_by_dedupe_key(dedupe)
            .await
            .unwrap_or(false)
    {
        return Ok(NotifyDecision::Suppressed(NotifySuppression::Duplicate));
    }

    if let Some(cap) = policy.daily_cap {
        let day_start = crate::earning::beijing_day_bounds(crate::earning::beijing_day(now)).0;
        let count = storage
            .count_bot_jobs_since(uid, "notify", Some(template), day_start)
            .await
            .unwrap_or(0);
        if count >= cap {
            return Ok(NotifyDecision::Suppressed(NotifySuppression::FrequencyCap));
        }
    }
    if let Some(secs) = policy.min_interval_secs.filter(|secs| *secs > 0) {
        let since = now - Duration::seconds(secs as i64);
        let count = storage
            .count_bot_jobs_since(uid, "notify", Some(template), since)
            .await
            .unwrap_or(0);
        if count >= 1 {
            return Ok(NotifyDecision::Suppressed(NotifySuppression::FrequencyCap));
        }
    }

    let (run_at, deferred_for_quiet_hours) = next_allowed_run_at(now, policy);
    let mut payload = serde_json::json!({ "template": template, "vars": event.vars });
    if let Some(buttons) = &event.buttons {
        payload["buttons"] = buttons.clone();
    }
    let job = BotJob {
        bot_username: bot.to_string(),
        chat_id: uid,
        job_kind: "notify".to_string(),
        dedupe_key: if dedupe.is_empty() {
            None
        } else {
            Some(dedupe.to_string())
        },
        payload,
        run_at,
        ..Default::default()
    };
    let saved = storage.enqueue_bot_job(&job).await?;
    Ok(NotifyDecision::Queued {
        job_id: saved.id,
        run_at,
        deferred_for_quiet_hours,
    })
}

fn next_allowed_run_at(now: DateTime<Utc>, policy: NotifyPolicy) -> (DateTime<Utc>, bool) {
    let (Some(start), Some(end)) = (policy.quiet_start_hour, policy.quiet_end_hour) else {
        return (now, false);
    };
    if start == end || start > 23 || end > 23 {
        return (now, false);
    }
    let tz = crate::earning::beijing_tz();
    let local = now.with_timezone(&tz);
    let hour = local.hour() as u8;
    let in_quiet = if start < end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    };
    if !in_quiet {
        return (now, false);
    }
    let date = local.date_naive();
    let target_date = if start < end {
        date
    } else if hour >= start {
        date + chrono::Duration::days(1)
    } else {
        date
    };
    let naive = target_date
        .and_hms_opt(end as u32, 0, 0)
        .expect("quiet end hour is valid");
    let run_at = tz
        .from_local_datetime(&naive)
        .single()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or(now);
    (run_at, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_registry_marks_digest_and_transactional_templates() {
        assert!(has_explicit_policy("daily_digest"));
        assert_eq!(policy_for_template("daily_digest").class, NotifyClass::Digest);
        assert_eq!(policy_for_template("daily_digest").daily_cap, Some(1));
        assert_eq!(policy_for_template("withdrawal_paid").class, NotifyClass::Transactional);
        assert!(!policy_for_template("withdrawal_paid").respect_opt_out);
        assert!(!has_explicit_policy("unknown_template"));
        assert_eq!(
            policy_for_template("unknown_template").class,
            NotifyClass::Transactional
        );
    }

    #[test]
    fn quiet_hours_defer_to_beijing_morning_and_transactional_is_immediate() {
        let tz = crate::earning::beijing_tz();
        let late = tz
            .with_ymd_and_hms(2026, 12, 22, 23, 30, 0)
            .unwrap()
            .with_timezone(&Utc);
        let morning = tz
            .with_ymd_and_hms(2026, 12, 23, 9, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let (run_at, deferred) = next_allowed_run_at(late, NotifyPolicy::digest());
        assert!(deferred);
        assert_eq!(run_at, morning);

        let early = tz
            .with_ymd_and_hms(2026, 12, 22, 8, 30, 0)
            .unwrap()
            .with_timezone(&Utc);
        let same_morning = tz
            .with_ymd_and_hms(2026, 12, 22, 9, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let (run_at, deferred) = next_allowed_run_at(early, NotifyPolicy::digest());
        assert!(deferred);
        assert_eq!(run_at, same_morning);

        let daytime = tz
            .with_ymd_and_hms(2026, 12, 22, 10, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let (run_at, deferred) = next_allowed_run_at(daytime, NotifyPolicy::digest());
        assert!(!deferred);
        assert_eq!(run_at, daytime);

        let (run_at, deferred) = next_allowed_run_at(late, NotifyPolicy::transactional());
        assert!(!deferred);
        assert_eq!(run_at, late);
    }
}
