//! 统一收益引擎：规则、邀请归因、收益入账与日结（唯一实现）。
//!
//! 核心原则（详见 docs/earning-contract.md）：
//! - 所有用户收益只走 `wallet_transactions`（append-only）+ `StorageRepository::credit_earning`；
//! - 不新建平行收益表；`adjust_wallet` 只用于后台人工调账；
//! - 奖励规则集中在 settings `earning_rules`，金额以最小货币单位（分，0.01 USDT）计；
//! - 日界统一北京时间（UTC+8），搜索类收益按自然日聚合后次日结算；
//! - 幂等由 `tx_id` 唯一键保证，上限在入账事务内校验。

use crate::error::{Result, SousouError};
use crate::traits::StorageRepository;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const EARNING_RULES_KEY: &str = "earning_rules";
pub const EARNING_SETTLEMENT_CURSOR_KEY: &str = "earning_settlement_cursor";
/// 日切宽限：跨过北京时间 00:00 后再等 15 分钟才结算前一天，避免漏掉 23:59 发起、
/// 过零点才 complete 的搜索任务（搜索聚合可能异步完成）。
pub const EARNING_SETTLEMENT_GRACE_MINUTES: i64 = 15;

pub const TX_KIND_PROMO_REWARD: &str = "promo_reward";
pub const TX_KIND_INVITE_REWARD: &str = "invite_reward";
pub const TX_KIND_SEARCH_REWARD: &str = "search_reward";
pub const TX_KIND_GROUP_UV_REWARD: &str = "group_uv_reward";
pub const TX_KIND_CHANNEL_REVENUE: &str = "channel_revenue";
pub const TX_KIND_EARNING_CLAWBACK: &str = "earning_clawback";

/// 允许由收益引擎发放的流水类型。后台人工调账仍使用 admin_credit/admin_debit。
pub const EARNING_TX_KINDS: &[&str] = &[
    TX_KIND_PROMO_REWARD,
    TX_KIND_INVITE_REWARD,
    TX_KIND_SEARCH_REWARD,
    TX_KIND_GROUP_UV_REWARD,
    TX_KIND_CHANNEL_REVENUE,
    TX_KIND_EARNING_CLAWBACK,
];

pub fn is_earning_tx_kind(kind: &str) -> bool {
    EARNING_TX_KINDS.contains(&kind)
}

pub fn beijing_tz() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("UTC+8 is a valid fixed offset")
}

pub fn beijing_day(now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&beijing_tz()).date_naive()
}

pub fn beijing_day_bounds(day: NaiveDate) -> (DateTime<Utc>, DateTime<Utc>) {
    let tz = beijing_tz();
    let local_start = day.and_hms_opt(0, 0, 0).expect("midnight is valid");
    let start = tz
        .from_local_datetime(&local_start)
        .single()
        .expect("fixed offset local time is unambiguous")
        .with_timezone(&Utc);
    (start, start + Duration::days(1))
}

pub fn day_str(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}

pub fn parse_day(raw: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").ok()
}

/// 解析 `/start a_<uid>` 深链中的邀请人 uid。
pub fn parse_start_referral(payload: &str) -> Option<i64> {
    payload
        .trim()
        .strip_prefix("a_")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|uid| *uid > 0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InviteRule {
    /// 邀请人与好友搜索返佣总开关。
    pub enabled: bool,
    /// 一级邀请奖励（分），仅在有效用户达成时发放一次。
    pub l1_cents: i64,
    /// 二级邀请奖励（分）。
    pub l2_cents: i64,
    /// 有效用户窗口：被邀请人绑定后 N 天内完成一次有效搜索。
    pub valid_within_days: i64,
    /// 好友有效搜索返佣开关（按日结算）。
    pub search_enabled: bool,
    /// 一级好友每次有效搜索返佣（分）。
    pub search_l1_per_valid_cents: i64,
    /// 二级好友每次有效搜索返佣（分）。
    pub search_l2_per_valid_cents: i64,
    /// 单个好友每日返佣上限（分；0 = 不限制）。
    pub search_friend_daily_cap_cents: i64,
    /// 单个受益人每日好友搜索返佣上限（分；0 = 不限制）。
    pub search_daily_cap_cents: i64,
    /// 单个受益人累计好友搜索返佣上限（分；0 = 不限制）。
    pub search_lifetime_cap_cents: i64,
    /// 全站每日好友搜索返佣上限（分；0 = 不限制）。
    pub search_global_daily_cap_cents: i64,
    /// 全站每日邀请奖励上限（分；0 = 不限制）。
    pub global_daily_cap_cents: i64,
}

impl Default for InviteRule {
    fn default() -> Self {
        Self {
            enabled: true,
            l1_cents: 20,
            l2_cents: 1,
            valid_within_days: 7,
            search_enabled: true,
            search_l1_per_valid_cents: 3,
            search_l2_per_valid_cents: 1,
            search_friend_daily_cap_cents: 30,
            search_daily_cap_cents: 300,
            search_lifetime_cap_cents: 3_000,
            search_global_daily_cap_cents: 50_000,
            global_daily_cap_cents: 100_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PromoRule {
    /// 昵称/简介任务奖励总开关。
    pub enabled: bool,
    pub badge_enabled: bool,
    pub bio_enabled: bool,
    /// 首次领取奖励（分）。
    pub first_cents: i64,
    /// 后续每日随机奖励下限（分）。
    pub daily_min_cents: i64,
    /// 后续每日随机奖励上限（分）。
    pub daily_max_cents: i64,
}

impl Default for PromoRule {
    fn default() -> Self {
        Self {
            enabled: true,
            badge_enabled: true,
            bio_enabled: true,
            first_cents: 50,
            daily_min_cents: 1,
            daily_max_cents: 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FollowChannelRule {
    pub enabled: bool,
    pub first_cents: i64,
    pub daily_min_cents: i64,
    pub daily_max_cents: i64,
}

impl Default for FollowChannelRule {
    fn default() -> Self {
        Self {
            enabled: true,
            first_cents: 30,
            daily_min_cents: 1,
            daily_max_cents: 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GroupUvRule {
    pub enabled: bool,
    /// 每个群每日去重搜索用户的分成（分）。
    pub cents_per_uv: i64,
    /// 单群每日分成上限（分；0 = 不限制）。
    pub group_daily_cap_cents: i64,
    /// 全站每日群搜索分成上限（分；0 = 不限制）。
    pub global_daily_cap_cents: i64,
}

impl Default for GroupUvRule {
    fn default() -> Self {
        Self {
            enabled: true,
            cents_per_uv: 2,
            group_daily_cap_cents: 0,
            global_daily_cap_cents: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct EarningRules {
    pub invite: InviteRule,
    pub promo: PromoRule,
    pub follow_channel: FollowChannelRule,
    pub group_uv: GroupUvRule,
}

pub fn validate_rules(rules: &EarningRules) -> Result<()> {
    let bad = |msg: &str| Err(SousouError::Config(format!("earning_rules: {msg}")));
    let i = &rules.invite;
    if i.l1_cents < 0
        || i.l2_cents < 0
        || i.search_l1_per_valid_cents < 0
        || i.search_l2_per_valid_cents < 0
    {
        return bad("邀请奖励/搜索返佣金额不能为负");
    }
    if i.valid_within_days < 1 || i.valid_within_days > 90 {
        return bad("有效用户窗口必须在 1–90 天");
    }
    if i.search_friend_daily_cap_cents < 0
        || i.search_daily_cap_cents < 0
        || i.search_lifetime_cap_cents < 0
        || i.search_global_daily_cap_cents < 0
        || i.global_daily_cap_cents < 0
    {
        return bad("邀请/搜索返佣上限不能为负");
    }
    let p = &rules.promo;
    if p.first_cents < 0 || p.daily_min_cents < 0 || p.daily_max_cents < 0 {
        return bad("推广任务奖励金额不能为负");
    }
    if p.daily_min_cents > p.daily_max_cents {
        return bad("推广任务每日随机下限不能大于上限");
    }
    let f = &rules.follow_channel;
    if f.first_cents < 0 || f.daily_min_cents < 0 || f.daily_max_cents < 0 {
        return bad("关注频道奖励金额不能为负");
    }
    if f.daily_min_cents > f.daily_max_cents {
        return bad("关注频道每日随机下限不能大于上限");
    }
    let u = &rules.group_uv;
    if u.cents_per_uv < 0 || u.group_daily_cap_cents < 0 || u.global_daily_cap_cents < 0 {
        return bad("群搜索分成金额/上限不能为负");
    }
    Ok(())
}

pub async fn load_rules(storage: &dyn StorageRepository) -> Result<EarningRules> {
    match storage.get_setting(EARNING_RULES_KEY).await? {
        Some(v) => {
            let rules: EarningRules = serde_json::from_value(v)
                .map_err(|e| SousouError::Config(format!("earning_rules 无法解析: {e}")))?;
            validate_rules(&rules)?;
            Ok(rules)
        }
        None => Ok(EarningRules::default()),
    }
}

pub async fn save_rules(storage: &dyn StorageRepository, rules: &EarningRules) -> Result<()> {
    validate_rules(rules)?;
    let value = serde_json::to_value(rules).map_err(|e| SousouError::Internal(e.to_string()))?;
    storage.put_setting(EARNING_RULES_KEY, &value).await
}

/// 邀请归因（first-touch）。只有未产生过搜索记录的新用户才能被归因；不信任客户端参数。
pub async fn attribute_referral(
    storage: &dyn StorageRepository,
    invitee_uid: i64,
    inviter_uid: i64,
    source_bot_username: &str,
) -> Result<bool> {
    if invitee_uid <= 0 || inviter_uid <= 0 || invitee_uid == inviter_uid {
        return Ok(false);
    }
    if storage.get_referral(invitee_uid).await?.is_some() {
        return Ok(false);
    }
    if storage.user_has_search_activity(invitee_uid).await? {
        return Ok(false);
    }
    let inviter_ref = storage.get_referral(inviter_uid).await?;
    if let Some(r) = &inviter_ref {
        // 防止 A→B 后再 B→A 的循环邀请（含二级链路）。
        if r.inviter_uid == invitee_uid || r.grand_uid == Some(invitee_uid) {
            return Ok(false);
        }
    }
    let grand_uid = match inviter_ref {
        Some(r)
            if r.inviter_uid > 0
                && r.inviter_uid != invitee_uid
                && r.inviter_uid != inviter_uid =>
        {
            Some(r.inviter_uid)
        }
        _ => None,
    };
    let referral = Referral {
        invitee_uid,
        inviter_uid,
        grand_uid,
        source_bot_username: source_bot_username.trim().to_string(),
        created_at: Utc::now(),
    };
    storage.bind_referral(&referral).await
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Referral {
    pub invitee_uid: i64,
    pub inviter_uid: i64,
    pub grand_uid: Option<i64>,
    pub source_bot_username: String,
    pub created_at: DateTime<Utc>,
}

/// 统一收益入账请求（storage 事务内校验幂等与上限后写余额 + 不可变流水）。
#[derive(Debug, Clone)]
pub struct EarningCreditRequest {
    pub beneficiary_uid: i64,
    pub amount_cents: i64,
    /// 只能是 EARNING_TX_KINDS 之一。
    pub tx_kind: String,
    /// 全局唯一幂等键。
    pub tx_id: String,
    pub memo: String,
    /// 来源对象引用（群 ID / 好友 uid / 任务名 / bot username 等），用于聚合与审计。
    pub source_ref: String,
    /// 收益归属自然日（北京时间），用于日上限统计与审计。
    pub earning_day: Option<NaiveDate>,
    pub user_daily_cap_cents: Option<i64>,
    pub user_lifetime_cap_cents: Option<i64>,
    pub global_daily_cap_cents: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EarningCreditOutcome {
    Credited,
    Duplicate,
    Capped,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InviteRewardCandidate {
    pub invitee_uid: i64,
    pub beneficiary_uid: i64,
    /// 1 = 直接邀请，2 = 二级邀请。
    pub level: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchRewardCandidate {
    pub invitee_uid: i64,
    pub inviter_uid: i64,
    pub grand_uid: Option<i64>,
    pub valid_searches: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupUvRewardCandidate {
    pub group_id: i64,
    pub owner_tg_uid: i64,
    pub unique_searchers: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchRewardCredit {
    pub beneficiary_uid: i64,
    pub invitee_uid: i64,
    pub level: i32,
    pub amount_cents: i64,
    pub tx_id: String,
    pub memo: String,
    pub source_ref: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EarningSettlementSummary {
    pub days: Vec<String>,
    pub invite_credited: u32,
    pub search_credited: u32,
    pub group_uv_credited: u32,
    pub credited_cents: i64,
    pub duplicates: u32,
    pub capped: u32,
}

impl EarningSettlementSummary {
    fn record(&mut self, outcome: EarningCreditOutcome, amount: i64) {
        match outcome {
            EarningCreditOutcome::Credited => self.credited_cents += amount,
            EarningCreditOutcome::Duplicate => self.duplicates += 1,
            EarningCreditOutcome::Capped => self.capped += 1,
        }
    }

    fn merge(&mut self, other: EarningSettlementSummary) {
        self.days.extend(other.days);
        self.invite_credited += other.invite_credited;
        self.search_credited += other.search_credited;
        self.group_uv_credited += other.group_uv_credited;
        self.credited_cents += other.credited_cents;
        self.duplicates += other.duplicates;
        self.capped += other.capped;
    }
}

fn cap(value: i64) -> Option<i64> {
    (value > 0).then_some(value)
}

/// 纯函数：根据邀请规则计算某天每个好友的搜索返佣明细（尚不入账）。
pub fn compute_search_reward_credits(
    rules: &EarningRules,
    day: NaiveDate,
    candidates: &[SearchRewardCandidate],
) -> Vec<SearchRewardCredit> {
    let ds = day_str(day);
    let mut out = Vec::new();
    if !rules.invite.enabled || !rules.invite.search_enabled {
        return out;
    }
    let friend_cap = rules.invite.search_friend_daily_cap_cents;
    for c in candidates {
        let searches = c.valid_searches.max(0);
        if searches == 0 || c.invitee_uid <= 0 {
            continue;
        }
        let chop = |amount: i64| {
            if friend_cap > 0 {
                amount.min(friend_cap)
            } else {
                amount
            }
        };
        let l1 = chop(searches.saturating_mul(rules.invite.search_l1_per_valid_cents));
        if l1 > 0 && c.inviter_uid > 0 && c.inviter_uid != c.invitee_uid {
            out.push(SearchRewardCredit {
                beneficiary_uid: c.inviter_uid,
                invitee_uid: c.invitee_uid,
                level: 1,
                amount_cents: l1,
                tx_id: format!("search:l1:{}:{}:{}", c.inviter_uid, c.invitee_uid, ds),
                memo: format!("好友搜索返佣 L1 {ds}（{} 次有效搜索）", searches),
                source_ref: format!("invitee:{}", c.invitee_uid),
            });
        }
        if let Some(grand) = c.grand_uid {
            let l2 = chop(searches.saturating_mul(rules.invite.search_l2_per_valid_cents));
            if l2 > 0 && grand > 0 && grand != c.invitee_uid && grand != c.inviter_uid {
                out.push(SearchRewardCredit {
                    beneficiary_uid: grand,
                    invitee_uid: c.invitee_uid,
                    level: 2,
                    amount_cents: l2,
                    tx_id: format!("search:l2:{}:{}:{}", grand, c.invitee_uid, ds),
                    memo: format!("好友搜索返佣 L2 {ds}（{} 次有效搜索）", searches),
                    source_ref: format!("invitee:{}", c.invitee_uid),
                });
            }
        }
    }
    out
}

/// 结算一个北京时间自然日（幂等；可安全重跑）：
/// 群搜索分成（去重用户/群/日）+ 好友搜索返佣（一级/二级）。
pub async fn settle_earnings_day(
    storage: &dyn StorageRepository,
    rules: &EarningRules,
    day: NaiveDate,
) -> Result<EarningSettlementSummary> {
    let (start, end) = beijing_day_bounds(day);
    let ds = day_str(day);
    let mut summary = EarningSettlementSummary {
        days: vec![ds.clone()],
        ..Default::default()
    };

    if rules.group_uv.enabled && rules.group_uv.cents_per_uv > 0 {
        for row in storage.list_group_uv_reward_candidates(start, end).await? {
            if row.owner_tg_uid <= 0 || row.unique_searchers <= 0 {
                continue;
            }
            let mut amount = row
                .unique_searchers
                .saturating_mul(rules.group_uv.cents_per_uv);
            if rules.group_uv.group_daily_cap_cents > 0 {
                amount = amount.min(rules.group_uv.group_daily_cap_cents);
            }
            if amount <= 0 {
                continue;
            }
            let req = EarningCreditRequest {
                beneficiary_uid: row.owner_tg_uid,
                amount_cents: amount,
                tx_kind: TX_KIND_GROUP_UV_REWARD.to_string(),
                tx_id: format!("uv:{}:{}", row.group_id, ds),
                memo: format!("群搜索分成 {ds}（{} 位独立搜索用户）", row.unique_searchers),
                source_ref: format!("group:{}", row.group_id),
                earning_day: Some(day),
                user_daily_cap_cents: None,
                user_lifetime_cap_cents: None,
                global_daily_cap_cents: cap(rules.group_uv.global_daily_cap_cents),
            };
            let outcome = storage.credit_earning(&req).await?;
            if outcome == EarningCreditOutcome::Credited {
                summary.group_uv_credited += 1;
            }
            summary.record(outcome, amount);
        }
    }

    if rules.invite.enabled && rules.invite.search_enabled {
        let rows = storage.list_search_reward_candidates(start, end).await?;
        for credit in compute_search_reward_credits(rules, day, &rows) {
            let req = EarningCreditRequest {
                beneficiary_uid: credit.beneficiary_uid,
                amount_cents: credit.amount_cents,
                tx_kind: TX_KIND_SEARCH_REWARD.to_string(),
                tx_id: credit.tx_id,
                memo: credit.memo,
                source_ref: credit.source_ref,
                earning_day: Some(day),
                user_daily_cap_cents: cap(rules.invite.search_daily_cap_cents),
                user_lifetime_cap_cents: cap(rules.invite.search_lifetime_cap_cents),
                global_daily_cap_cents: cap(rules.invite.search_global_daily_cap_cents),
            };
            let outcome = storage.credit_earning(&req).await?;
            if outcome == EarningCreditOutcome::Credited {
                summary.search_credited += 1;
            }
            summary.record(outcome, credit.amount_cents);
        }
    }

    Ok(summary)
}

/// 一次性邀请奖励：被邀请人在有效窗口内完成至少一次有效搜索后，一级/二级各发一次。
async fn settle_invite_rewards(
    storage: &dyn StorageRepository,
    rules: &EarningRules,
    now: DateTime<Utc>,
) -> Result<EarningSettlementSummary> {
    let mut summary = EarningSettlementSummary::default();
    if !rules.invite.enabled || (rules.invite.l1_cents <= 0 && rules.invite.l2_cents <= 0) {
        return Ok(summary);
    }
    let today = beijing_day(now);
    let ds = day_str(today);
    for c in storage
        .list_pending_invite_rewards(rules.invite.valid_within_days)
        .await?
    {
        let amount = if c.level == 1 {
            rules.invite.l1_cents
        } else {
            rules.invite.l2_cents
        };
        if amount <= 0 || c.beneficiary_uid <= 0 || c.beneficiary_uid == c.invitee_uid {
            continue;
        }
        let req = EarningCreditRequest {
            beneficiary_uid: c.beneficiary_uid,
            amount_cents: amount,
            tx_kind: TX_KIND_INVITE_REWARD.to_string(),
            tx_id: format!(
                "invite:l{}:{}:{}",
                c.level, c.beneficiary_uid, c.invitee_uid
            ),
            memo: format!("邀请奖励 L{}（好友 {} 有效）", c.level, c.invitee_uid),
            source_ref: format!("invitee:{}", c.invitee_uid),
            earning_day: Some(today),
            user_daily_cap_cents: None,
            user_lifetime_cap_cents: None,
            global_daily_cap_cents: cap(rules.invite.global_daily_cap_cents),
        };
        let outcome = storage.credit_earning(&req).await?;
        if outcome == EarningCreditOutcome::Credited {
            summary.invite_credited += 1;
            summary.days.push(ds.clone());
        }
        summary.record(outcome, amount);
    }
    summary.days.sort();
    summary.days.dedup();
    Ok(summary)
}

/// 周期结算入口（服务端后台每 5 分钟调用；幂等，可重入）：
/// 1. 按游标补结已完成的北京时间自然日（首次运行从当天开始，不追溯历史）；
/// 2. 发放已达标的邀请奖励。
pub async fn settle_earnings(
    storage: &dyn StorageRepository,
    now: DateTime<Utc>,
) -> Result<EarningSettlementSummary> {
    let rules = load_rules(storage).await?;
    let today = beijing_day(now);
    let stored = storage
        .get_setting(EARNING_SETTLEMENT_CURSOR_KEY)
        .await?
        .and_then(|v| v.as_str().map(str::to_string))
        .and_then(|s| parse_day(&s));
    let mut cursor = match stored {
        Some(day) if day <= today => day,
        _ => {
            storage
                .put_setting(
                    EARNING_SETTLEMENT_CURSOR_KEY,
                    &serde_json::Value::String(day_str(today)),
                )
                .await?;
            today
        }
    };
    let cutoff_day = beijing_day(now - Duration::minutes(EARNING_SETTLEMENT_GRACE_MINUTES));
    let mut summary = EarningSettlementSummary::default();
    let mut advanced = false;
    while cursor < cutoff_day {
        let day_summary = settle_earnings_day(storage, &rules, cursor).await?;
        summary.merge(day_summary);
        let Some(next) = cursor.succ_opt() else { break };
        cursor = next;
        advanced = true;
    }
    if advanced {
        storage
            .put_setting(
                EARNING_SETTLEMENT_CURSOR_KEY,
                &serde_json::Value::String(day_str(cursor)),
            )
            .await?;
    }
    let invites = settle_invite_rewards(storage, &rules, now).await?;
    summary.merge(invites);
    Ok(summary)
}

/// `settle_earnings` 的便捷入口（服务端/后台无需额外引入 chrono 依赖）。
pub async fn settle_earnings_now(
    storage: &dyn StorageRepository,
) -> Result<EarningSettlementSummary> {
    settle_earnings(storage, Utc::now()).await
}

/// 邀请页「预计今日搜索收益」：按当日搜索任务与当前规则估算（实际次日结算）。
pub async fn estimate_today_search_reward_cents(
    storage: &dyn StorageRepository,
    rules: &EarningRules,
    beneficiary_uid: i64,
    now: DateTime<Utc>,
) -> Result<i64> {
    if !rules.invite.enabled || !rules.invite.search_enabled || beneficiary_uid <= 0 {
        return Ok(0);
    }
    let day = beijing_day(now);
    let (start, end) = beijing_day_bounds(day);
    let rows = storage.list_search_reward_candidates(start, end).await?;
    Ok(compute_search_reward_credits(rules, day, &rows)
        .into_iter()
        .filter(|c| c.beneficiary_uid == beneficiary_uid)
        .map(|c| c.amount_cents)
        .sum())
}

/// 推广任务奖励金额（纯函数；`prior_claims` 为同任务已领取次数，`rand` 用于随机下限到上限）。
pub fn promo_reward_cents(
    rules: &EarningRules,
    kind: &str,
    prior_claims: i64,
    rand: u32,
) -> Option<i64> {
    let (enabled, first, min, max) = match kind {
        "badge" => (
            rules.promo.enabled && rules.promo.badge_enabled,
            rules.promo.first_cents,
            rules.promo.daily_min_cents,
            rules.promo.daily_max_cents,
        ),
        "bio" => (
            rules.promo.enabled && rules.promo.bio_enabled,
            rules.promo.first_cents,
            rules.promo.daily_min_cents,
            rules.promo.daily_max_cents,
        ),
        "follow" => (
            rules.follow_channel.enabled,
            rules.follow_channel.first_cents,
            rules.follow_channel.daily_min_cents,
            rules.follow_channel.daily_max_cents,
        ),
        _ => return None,
    };
    if !enabled {
        return None;
    }
    let cents = if prior_claims <= 0 {
        first
    } else if max <= min {
        min
    } else {
        min + (rand as i64 % (max - min + 1))
    };
    (cents > 0).then_some(cents)
}

/// 读取某用户各收益类型的累计流水（用于「联盟/邀请」衍生余额展示）。
pub async fn earning_totals_by_kind(
    storage: &dyn StorageRepository,
    beneficiary_uid: i64,
) -> Result<HashMap<String, i64>> {
    storage.sum_earning_by_kind(beneficiary_uid).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beijing_day_bounds_are_utc_minus_8h() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let (start, end) = beijing_day_bounds(day);
        assert_eq!(start.to_rfc3339(), "2026-12-18T16:00:00+00:00");
        assert_eq!(end.to_rfc3339(), "2026-12-19T16:00:00+00:00");
        let now = DateTime::parse_from_rfc3339("2026-12-19T16:00:01+00:00")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            beijing_day(now),
            NaiveDate::from_ymd_opt(2026, 12, 20).unwrap()
        );
    }

    #[test]
    fn settlement_waits_grace_period_after_midnight() {
        let just_after_midnight = DateTime::parse_from_rfc3339("2026-12-19T16:05:00+00:00")
            .unwrap()
            .with_timezone(&Utc);
        let cutoff =
            beijing_day(just_after_midnight - Duration::minutes(EARNING_SETTLEMENT_GRACE_MINUTES));
        assert_eq!(cutoff, NaiveDate::from_ymd_opt(2026, 12, 19).unwrap());
        let after_grace = DateTime::parse_from_rfc3339("2026-12-19T16:20:00+00:00")
            .unwrap()
            .with_timezone(&Utc);
        let cutoff = beijing_day(after_grace - Duration::minutes(EARNING_SETTLEMENT_GRACE_MINUTES));
        assert_eq!(cutoff, NaiveDate::from_ymd_opt(2026, 12, 20).unwrap());
    }

    #[test]
    fn parses_start_referral_payload() {
        assert_eq!(parse_start_referral("a_12345"), Some(12345));
        assert_eq!(parse_start_referral("q_abc"), None);
        assert_eq!(parse_start_referral("a_0"), None);
        assert_eq!(parse_start_referral("a_-3"), None);
    }

    #[test]
    fn search_rewards_respect_friend_cap_and_levels() {
        let mut rules = EarningRules::default();
        rules.invite.search_l1_per_valid_cents = 3;
        rules.invite.search_l2_per_valid_cents = 1;
        rules.invite.search_friend_daily_cap_cents = 30;
        let day = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let rows = vec![SearchRewardCandidate {
            invitee_uid: 200,
            inviter_uid: 100,
            grand_uid: Some(50),
            valid_searches: 100,
        }];
        let credits = compute_search_reward_credits(&rules, day, &rows);
        assert_eq!(credits.len(), 2);
        assert_eq!(credits[0].beneficiary_uid, 100);
        assert_eq!(credits[0].amount_cents, 30);
        assert_eq!(credits[0].tx_id, "search:l1:100:200:2026-12-19");
        assert_eq!(credits[1].beneficiary_uid, 50);
        assert_eq!(credits[1].amount_cents, 30);
    }

    #[test]
    fn promo_reward_picks_first_then_daily_range() {
        let rules = EarningRules::default();
        assert_eq!(promo_reward_cents(&rules, "badge", 0, 3), Some(50));
        let repeat = promo_reward_cents(&rules, "badge", 1, 99).unwrap();
        assert!((1..=5).contains(&repeat));
        assert_eq!(promo_reward_cents(&rules, "follow", 0, 0), Some(30));
        assert_eq!(promo_reward_cents(&rules, "unknown", 0, 0), None);
    }

    #[test]
    fn validates_rules_bounds() {
        let mut rules = EarningRules::default();
        assert!(validate_rules(&rules).is_ok());
        rules.promo.daily_min_cents = 10;
        rules.promo.daily_max_cents = 1;
        assert!(validate_rules(&rules).is_err());
    }
}
