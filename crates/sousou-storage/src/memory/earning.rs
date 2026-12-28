//! `earning` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::*;

#[async_trait]
impl EarningStore for MemoryStorage {
    async fn get_referral(&self, invitee_uid: i64) -> Result<Option<Referral>> {
        Ok(self.referrals.read().get(&invitee_uid).cloned())
    }

    async fn bind_referral(&self, referral: &Referral) -> Result<bool> {
        let mut map = self.referrals.write();
        if map.contains_key(&referral.invitee_uid) {
            return Ok(false);
        }
        map.insert(referral.invitee_uid, referral.clone());
        Ok(true)
    }

    async fn user_has_search_activity(&self, tg_user_id: i64) -> Result<bool> {
        Ok(self
            .search_tasks
            .read()
            .iter()
            .any(|t| t.tg_user_id == Some(tg_user_id)))
    }

    async fn count_earning_events(&self, beneficiary_uid: i64, tx_kind: &str, source_ref: &str) -> Result<i64> {
        Ok(self
            .ledger
            .read()
            .iter()
            .filter(|t| {
                t.tg_user_id == beneficiary_uid
                    && t.tx_kind == tx_kind
                    && t.source_ref == source_ref
                    && t.balance_kind == "earning"
                    && t.amount_cents > 0
            })
            .count() as i64)
    }

    async fn credit_earning(&self, req: &EarningCreditRequest) -> Result<EarningCreditOutcome> {
        if req.amount_cents <= 0 {
            return Err(SousouError::Internal("earning amount must be positive".into()));
        }
        if req.beneficiary_uid <= 0 {
            return Err(SousouError::Internal("earning beneficiary must be positive".into()));
        }
        if req.tx_id.trim().is_empty() {
            return Err(SousouError::Internal("earning tx_id must not be empty".into()));
        }
        if !is_earning_tx_kind(&req.tx_kind) {
            return Err(SousouError::Internal(format!("unsupported earning tx_kind: {}", req.tx_kind)));
        }
        let has_caps = req.user_daily_cap_cents.is_some()
            || req.user_lifetime_cap_cents.is_some()
            || req.global_daily_cap_cents.is_some();
        if has_caps && req.earning_day.is_none() {
            return Err(SousouError::Internal("earning caps require earning_day".into()));
        }
        let _guard = self.money_lock.lock();
        if self.seen_txs.contains_key(&req.tx_id) {
            return Ok(EarningCreditOutcome::Duplicate);
        }
        {
            let ledger = self.ledger.read();
            if let Some(cap) = req.user_daily_cap_cents {
                let day = req.earning_day.expect("checked earning_day");
                let spent: i64 = ledger
                    .iter()
                    .filter(|t| {
                        t.tg_user_id == req.beneficiary_uid
                            && t.tx_kind == req.tx_kind
                            && t.balance_kind == "earning"
                            && t.amount_cents > 0
                            && t.earning_day == Some(day)
                    })
                    .map(|t| t.amount_cents)
                    .sum();
                if spent.saturating_add(req.amount_cents) > cap {
                    return Ok(EarningCreditOutcome::Capped);
                }
            }
            if let Some(cap) = req.user_lifetime_cap_cents {
                let spent: i64 = ledger
                    .iter()
                    .filter(|t| {
                        t.tg_user_id == req.beneficiary_uid
                            && t.tx_kind == req.tx_kind
                            && t.balance_kind == "earning"
                            && t.amount_cents > 0
                    })
                    .map(|t| t.amount_cents)
                    .sum();
                if spent.saturating_add(req.amount_cents) > cap {
                    return Ok(EarningCreditOutcome::Capped);
                }
            }
            if let Some(cap) = req.global_daily_cap_cents {
                let day = req.earning_day.expect("checked earning_day");
                let spent: i64 = ledger
                    .iter()
                    .filter(|t| {
                        t.tx_kind == req.tx_kind
                            && t.balance_kind == "earning"
                            && t.amount_cents > 0
                            && t.earning_day == Some(day)
                    })
                    .map(|t| t.amount_cents)
                    .sum();
                if spent.saturating_add(req.amount_cents) > cap {
                    return Ok(EarningCreditOutcome::Capped);
                }
            }
        }
        {
            let mut w = self.wallet_mut(req.beneficiary_uid);
            w.earning_balance_cents += req.amount_cents;
            w.total_earned_cents += req.amount_cents;
        }
        if !self.push_ledger_src(&crate::LedgerSrcRow {
            tx_id: &req.tx_id,
            tg_user_id: req.beneficiary_uid,
            tx_kind: &req.tx_kind,
            balance: BalanceKind::Earning,
            amount_cents: req.amount_cents,
            memo: &req.memo,
            source_ref: &req.source_ref,
            earning_day: req.earning_day,
        }) {
            // Should be unreachable under money_lock; keep the wallet untouched if it happens.
            let mut w = self.wallet_mut(req.beneficiary_uid);
            w.earning_balance_cents -= req.amount_cents;
            w.total_earned_cents -= req.amount_cents;
            return Ok(EarningCreditOutcome::Duplicate);
        }
        Ok(EarningCreditOutcome::Credited)
    }

    async fn sum_earning_by_kind(&self, beneficiary_uid: i64) -> Result<HashMap<String, i64>> {
        let mut out: HashMap<String, i64> = HashMap::new();
        for t in self
            .ledger
            .read()
            .iter()
            .filter(|t| t.tg_user_id == beneficiary_uid && t.balance_kind == "earning")
        {
            *out.entry(t.tx_kind.clone()).or_insert(0) += t.amount_cents;
        }
        Ok(out)
    }

    async fn list_pending_invite_rewards(&self, valid_within_days: i64) -> Result<Vec<InviteRewardCandidate>> {
        let days = valid_within_days.clamp(1, 90);
        let referrals: Vec<Referral> = self.referrals.read().values().cloned().collect();
        let tasks = self.search_tasks.read();
        let valid_invitee = |r: &Referral| {
            tasks.iter().any(|t| {
                t.tg_user_id == Some(r.invitee_uid)
                    && t.status == "done"
                    && t.result_count > 0
                    && !t.keyword.trim().is_empty()
                    && matches!(t.entry_kind.as_str(), "bot_private" | "own_search_group" | "miniapp")
                    && t.created_at.map(|at| {
                        at >= r.created_at && at <= r.created_at + Duration::days(days)
                    }).unwrap_or(false)
            })
        };
        let mut out = Vec::new();
        for r in referrals {
            if r.inviter_uid > 0 && r.inviter_uid != r.invitee_uid && valid_invitee(&r) {
                let tx_id = format!("invite:l1:{}:{}", r.inviter_uid, r.invitee_uid);
                if !self.seen_txs.contains_key(&tx_id) {
                    out.push(InviteRewardCandidate {
                        invitee_uid: r.invitee_uid,
                        beneficiary_uid: r.inviter_uid,
                        level: 1,
                    });
                }
            }
            if let Some(grand) = r.grand_uid {
                if grand > 0 && grand != r.invitee_uid && grand != r.inviter_uid && valid_invitee(&r) {
                    let tx_id = format!("invite:l2:{}:{}", grand, r.invitee_uid);
                    if !self.seen_txs.contains_key(&tx_id) {
                        out.push(InviteRewardCandidate {
                            invitee_uid: r.invitee_uid,
                            beneficiary_uid: grand,
                            level: 2,
                        });
                    }
                }
            }
        }
        out.sort_by_key(|c| (c.level, c.beneficiary_uid, c.invitee_uid));
        Ok(out)
    }

    async fn list_search_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<SearchRewardCandidate>> {
        let referrals: Vec<Referral> = self.referrals.read().values().cloned().collect();
        let tasks = self.search_tasks.read();
        let mut out = Vec::new();
        for r in referrals {
            let n = tasks
                .iter()
                .filter(|t| {
                    t.tg_user_id == Some(r.invitee_uid)
                        && t.status == "done"
                        && t.result_count > 0
                        && !t.keyword.trim().is_empty()
                        && matches!(t.entry_kind.as_str(), "bot_private" | "own_search_group" | "miniapp")
                        && t.created_at.map(|at| at >= r.created_at && at >= start && at < end).unwrap_or(false)
                })
                .count() as i64;
            if n > 0 {
                out.push(SearchRewardCandidate {
                    invitee_uid: r.invitee_uid,
                    inviter_uid: r.inviter_uid,
                    grand_uid: r.grand_uid,
                    valid_searches: n,
                });
            }
        }
        Ok(out)
    }

    async fn list_group_uv_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<GroupUvRewardCandidate>> {
        let groups: Vec<GroupSettings> = self.groups.iter().map(|g| g.value().clone()).collect();
        let tasks = self.search_tasks.read();
        let mut out = Vec::new();
        for g in groups {
            if g.owner_tg_uid <= 0 {
                continue;
            }
            let mut users = HashSet::new();
            for t in tasks.iter() {
                if t.source_group_id != Some(g.chat_id)
                    || t.entry_kind != "own_search_group"
                    || t.status != "done"
                    || t.result_count <= 0
                    || t.keyword.trim().is_empty()
                {
                    continue;
                }
                let Some(uid) = t.tg_user_id else { continue };
                if uid <= 0 || uid == g.owner_tg_uid {
                    continue;
                }
                let Some(at) = t.created_at else { continue };
                if at >= start && at < end {
                    users.insert(uid);
                }
            }
            if !users.is_empty() {
                out.push(GroupUvRewardCandidate {
                    group_id: g.chat_id,
                    owner_tg_uid: g.owner_tg_uid,
                    unique_searchers: users.len() as i64,
                });
            }
        }
        Ok(out)
    }

}
