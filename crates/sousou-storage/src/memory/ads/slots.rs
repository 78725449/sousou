//! `ads::slots` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::super::*;

#[async_trait]
impl AdsSlotsStore for MemoryStorage {
    async fn list_active_ads(&self, include_nsfw: bool) -> Result<Vec<AdCampaign>> {
        Ok(self
            .ads
            .iter()
            .filter(|a| {
                let c = a.value();
                let prepaid = c.prepaid || c.order_id.is_some();
                let owner_can_pay = prepaid
                    || !c.is_wallet_billed()
                    || self
                        .wallets
                        .get(&c.owner_tg_uid)
                        .map(|w| w.ad_balance_cents > 0)
                        .unwrap_or(false);
                c.is_active
                    && c.audit_status == "approved"
                    && (prepaid || self.effective_spent_today(c) < c.daily_budget_cents)
                    && (include_nsfw || !c.is_nsfw)
                    && owner_can_pay
            })
            .map(|a| self.with_effective_spend(a.value()))
            .collect())
    }

    async fn create_ad_campaign(&self, mut ad: AdCampaign) -> Result<i64> {
        let id = if ad.id > 0 {
            // Keep the shared counter ahead of explicit ids so later auto ids never collide.
            self.next_id.fetch_max(ad.id + 1, Ordering::Relaxed);
            ad.id
        } else {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        };
        ad.id = id;
        self.ads.insert(id, ad);
        Ok(id)
    }

    async fn charge_ad_impression(&self, campaign_id: i64) -> Result<()> {
        let _guard = self.money_lock.lock();
        let Some(ad) = self.ads.get(&campaign_id).map(|a| a.clone()) else {
            return Ok(());
        };
        if ad.prepaid || ad.order_id.is_some() {
            if let Some(mut a) = self.ads.get_mut(&campaign_id) {
                a.impressions += 1;
            }
            return Ok(());
        }
        let today = Self::today();
        let (day, remainder) = self.ad_billing.get(&campaign_id).map(|b| *b).unwrap_or((today, 0));
        let acc = remainder as i64 + ad.bid_cpm_cents.max(0) as i64;
        let due_cents = acc / 1000;
        let new_remainder = (acc % 1000) as i32;

        let charged = if ad.is_wallet_billed() && due_cents > 0 {
            let charged = {
                let mut w = self.wallet_mut(ad.owner_tg_uid);
                let charged = due_cents.min(w.ad_balance_cents.max(0));
                w.ad_balance_cents -= charged;
                charged
            };
            if charged > 0 {
                self.bump_ledger(
                    &format!("adspend:{campaign_id}:{today}"),
                    ad.owner_tg_uid,
                    "ad_spend",
                    BalanceKind::Ad,
                    -charged,
                    &format!("campaign #{campaign_id} daily spend"),
                );
            }
            charged
        } else {
            due_cents
        };

        if let Some(mut a) = self.ads.get_mut(&campaign_id) {
            a.impressions += 1;
            a.spent_today_cents = if day == today { a.spent_today_cents + charged as i32 } else { charged as i32 };
            a.total_spent_cents += charged;
        }
        self.ad_billing.insert(campaign_id, (today, new_remainder));
        Ok(())
    }

    async fn record_ad_click(&self, campaign_id: i64) -> Result<Option<String>> {
        if let Some(mut ad) = self.ads.get_mut(&campaign_id) {
            ad.clicks += 1;
            return Ok(Some(ad.target_url.clone()));
        }
        Ok(None)
    }

    async fn list_ad_slots(&self, include_disabled: bool) -> Result<Vec<AdSlot>> {
        let mut slots: Vec<AdSlot> = self
            .ad_slots
            .read()
            .iter()
            .filter(|s| include_disabled || s.enabled)
            .cloned()
            .collect();
        slots.sort_by_key(|s| s.id);
        Ok(slots)
    }

    async fn get_ad_slot(&self, id: i64) -> Result<Option<AdSlot>> {
        Ok(self.ad_slots.read().iter().find(|s| s.id == id).cloned())
    }

    async fn upsert_ad_slot(&self, slot: &AdSlot) -> Result<AdSlot> {
        validate_ad_slot(slot)?;
        let key = slot.slot_key.trim().to_string();
        if key.is_empty() {
            return Err(SousouError::Config("ad_slot: slot_key 不能为空".into()));
        }
        let mut rows = self.ad_slots.write();
        if slot.id > 0 {
            if rows.iter().any(|s| s.id != slot.id && s.slot_key == key) {
                return Err(SousouError::Config("ad_slot: slot_key 已存在".into()));
            }
            let Some(existing) = rows.iter_mut().find(|s| s.id == slot.id) else {
                return Err(SousouError::NotFound(format!("ad slot #{}", slot.id)));
            };
            *existing = AdSlot {
                id: slot.id,
                slot_key: key,
                name: slot.name.trim().to_string(),
                kind: slot.kind.trim().to_string(),
                description: slot.description.trim().to_string(),
                price_cents: slot.price_cents,
                duration_days: slot.duration_days,
                capacity: slot.capacity,
                target_chat: slot.target_chat.trim().to_string(),
                revenue_share_bps: slot.revenue_share_bps,
                rank_prices_cents: slot.rank_prices_cents.clone(),
                enabled: slot.enabled,
            };
            Ok(existing.clone())
        } else {
            if rows.iter().any(|s| s.slot_key == key) {
                return Err(SousouError::Config("ad_slot: slot_key 已存在".into()));
            }
            let id = rows.iter().map(|s| s.id).max().unwrap_or(0) + 1;
            let created = AdSlot {
                id,
                slot_key: key,
                name: slot.name.trim().to_string(),
                kind: slot.kind.trim().to_string(),
                description: slot.description.trim().to_string(),
                price_cents: slot.price_cents,
                duration_days: slot.duration_days,
                capacity: slot.capacity,
                target_chat: slot.target_chat.trim().to_string(),
                revenue_share_bps: slot.revenue_share_bps,
                rank_prices_cents: slot.rank_prices_cents.clone(),
                enabled: slot.enabled,
            };
            rows.push(created.clone());
            Ok(created)
        }
    }

    async fn delete_ad_slot(&self, id: i64) -> Result<bool> {
        if self.ad_orders.read().iter().any(|o| o.slot_id == id) {
            return Ok(false);
        }
        let mut rows = self.ad_slots.write();
        let before = rows.len();
        rows.retain(|s| s.id != id);
        Ok(rows.len() != before)
    }

    async fn set_ad_inventory_reminder(
        &self,
        owner_tg_uid: i64,
        inventory_key: &str,
        subscribed: bool,
    ) -> Result<()> {
        let key = inventory_key.trim();
        if owner_tg_uid <= 0 || key.is_empty() {
            return Err(SousouError::Config("ad_reminder: 参数无效".into()));
        }
        let map_key = (owner_tg_uid, key.to_string());
        if subscribed {
            self.ad_inventory_reminders.insert(map_key, Utc::now());
        } else {
            self.ad_inventory_reminders.remove(&map_key);
        }
        Ok(())
    }

    async fn list_ad_inventory_reminders(&self, owner_tg_uid: i64) -> Result<Vec<String>> {
        let mut keys: Vec<String> = self
            .ad_inventory_reminders
            .iter()
            .filter(|e| e.key().0 == owner_tg_uid)
            .map(|e| e.key().1.clone())
            .collect();
        keys.sort();
        Ok(keys)
    }

    async fn count_ad_inventory_reminders(&self, inventory_key: &str) -> Result<i64> {
        let key = inventory_key.trim();
        Ok(self
            .ad_inventory_reminders
            .iter()
            .filter(|e| e.key().1 == key)
            .count() as i64)
    }

    async fn list_ad_revenue_candidates(&self) -> Result<Vec<AdRevenueCandidate>> {
        let orders = self.ad_orders.read();
        let groups: Vec<GroupSettings> = self.groups.iter().map(|g| g.value().clone()).collect();
        let mut out = Vec::new();
        for o in orders.iter() {
            if !matches!(o.status.as_str(), AD_ORDER_ACTIVE | AD_ORDER_COMPLETED)
                || o.revenue_share_bps <= 0
                || o.target_chat.trim().is_empty()
            {
                continue;
            }
            if self.seen_txs.contains_key(&format!("adrev:order:{}", o.id)) {
                continue;
            }
            let target = o.target_chat.trim();
            let owner = if let Ok(chat_id) = target.parse::<i64>() {
                groups.iter().find(|g| g.chat_id == chat_id).map(|g| g.owner_tg_uid)
            } else if let Some(username) = target.strip_prefix('@') {
                groups
                    .iter()
                    .find(|g| {
                        g.chat_username
                            .as_deref()
                            .is_some_and(|u| u.trim_start_matches('@').eq_ignore_ascii_case(username))
                    })
                    .map(|g| g.owner_tg_uid)
            } else {
                None
            };
            let Some(beneficiary_uid) = owner.filter(|u| *u > 0) else {
                continue;
            };
            out.push(AdRevenueCandidate {
                order_id: o.id,
                slot_id: o.slot_id,
                slot_name: o.slot_name.clone(),
                target_chat: o.target_chat.clone(),
                beneficiary_uid,
                price_cents: o.price_cents,
                revenue_share_bps: o.revenue_share_bps,
            });
        }
        Ok(out)
    }

}
