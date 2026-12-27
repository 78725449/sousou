//! MTProto 账号池的**租约数据结构**：`ActiveLease` / `AccountLease` / `ActiveMtprotoSlot`。
//!
//! 由 `mtproto_pool.rs`（父模块）`mod mtproto_leases;` 挂载并转出 `pub` 项
//! （对外路径仍是 `sousou_crawler::mtproto_pool::{AccountLease, ActiveMtprotoSlot}`）。
//! 池本体的编排逻辑（`acquire_lease_filtered` / `commit_lease` / `release_lease`）留在父文件。

use chrono::{DateTime, Utc};
use grammers_client::Client;
use grammers_tl_types as tl;
use sousou_core::*;

use super::mtproto_roles::{AccountRole, account_has_role};

/// 槽位上的租约占用标记（谁持有、是否交互式）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct ActiveLease {
    pub(super) role: AccountRole,
    pub(super) interactive: bool,
}

/// 一次协议号租约：调用方持有时该账号不会再被分配给其他任务；调用结束必须 release_lease。
pub struct AccountLease {
    pub account_id: String,
    pub role: AccountRole,
    pub interactive: bool,
    pub client: Client,
}

pub struct ActiveMtprotoSlot {
    pub meta: CrawlerAccount,
    pub client: Client,
    /// UTC day the daily counters below belong to; they reset when the day changes.
    pub(super) counters_day: chrono::NaiveDate,
    pub(super) similar_calls_today: u32,
    pub(super) last_similar_at: Option<DateTime<Utc>>,
    pub(super) active_lease: Option<ActiveLease>,
}

impl ActiveMtprotoSlot {
    /// 跨 UTC 日换日时重置当日计数（相似频道调用次数 / 加群次数）。
    pub(super) fn roll_day(&mut self) {
        let today = Utc::now().date_naive();
        if self.counters_day != today {
            self.counters_day = today;
            self.similar_calls_today = 0;
            self.meta.daily_joins = 0;
        }
    }
}

/// Minimum spacing between two similar-channel lookups on one account.
pub(super) const SIMILAR_CALL_SPACING: std::time::Duration = std::time::Duration::from_secs(20);

/// 单个 slot 可租判定：调用方必须已持有该 slot 的写锁。
/// 返回可租时 clone 出的 `(账号 id, client)`；flood_wait 到期会顺带把状态恢复成 healthy。
pub(super) fn slot_is_leaseable(
    slot: &mut ActiveMtprotoSlot,
    role: AccountRole,
    interactive: bool,
    only_account: Option<&str>,
    now: DateTime<Utc>,
    similar_daily_cap: u32,
    private_group_limit: i32,
) -> Option<(String, Client)> {
    slot.roll_day();
    let id = slot.meta.id.clone();
    if only_account.is_some_and(|only| id != only) {
        return None;
    }
    if slot.active_lease.is_some() {
        return None;
    }
    if slot.meta.status == "flood_wait" && slot.meta.flood_wait_until.is_none_or(|u| now >= u) {
        slot.meta.status = "healthy".to_string();
        slot.meta.flood_wait_until = None;
    }
    if slot.meta.status != "healthy"
        || slot.meta.flood_wait_until.is_some_and(|u| now < u)
        || (!interactive && slot.meta.cooldown_until.is_some_and(|u| u > now))
        || !account_has_role(&slot.meta, role)
    {
        return None;
    }
    let role_ok = match role {
        AccountRole::Similar => {
            let spaced = slot
                .last_similar_at
                .map(|t| (now - t).num_seconds() >= SIMILAR_CALL_SPACING.as_secs() as i64)
                .unwrap_or(true);
            spaced && slot.similar_calls_today < similar_daily_cap
        }
        AccountRole::Resident => {
            slot.meta.joined_groups_count < private_group_limit && slot.meta.daily_joins < 15
        }
        _ => true,
    };
    role_ok.then(|| (id.clone(), slot.client.clone()))
}

/// 租约领取成功后的记账：把共享预算用量（Similar 日计数）与租约占用写回 slot。
/// 调用方必须已持有该 slot 的写锁。
pub(super) fn commit_lease(
    slot: &mut ActiveMtprotoSlot,
    role: AccountRole,
    interactive: bool,
    budget: &RateLimitBudget,
    now: DateTime<Utc>,
) {
    slot.roll_day();
    if role == AccountRole::Similar {
        slot.similar_calls_today = budget.window_count.max(0) as u32;
        slot.last_similar_at = Some(now);
    } else if role == AccountRole::Resident {
        slot.meta.joined_groups_count += 1;
        slot.meta.daily_joins += 1;
    }
    slot.active_lease = Some(ActiveLease { role, interactive });
}

/// 从 TL chat 列表里提取带 username 的频道（小写化），供 similar 频道发现去重。
pub(super) fn extract_usernames_from_tl_chats(chats: &[tl::enums::Chat]) -> Vec<String> {
    let mut out = Vec::new();
    for chat in chats {
        if let tl::enums::Chat::Channel(c) = chat
            && let Some(u) = &c.username
        {
            out.push(u.to_ascii_lowercase());
        }
    }
    out
}
