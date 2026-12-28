//! `ads::fulfill` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::super::*;

#[async_trait]
impl AdsFulfillStore for MemoryStorage {
    async fn review_ad_order(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdOrder>> {
        let _guard = self.money_lock.lock();
        let Some(existing) = self.ad_orders.read().iter().find(|o| o.id == id).cloned() else {
            return Ok(None);
        };
        if existing.status != AD_ORDER_PENDING_REVIEW {
            return Err(SousouError::Config(format!(
                "订单当前状态为 {}，不能审核",
                existing.status
            )));
        }
        if approve && existing.kind == AD_KIND_KEYWORD_RANK && existing.target_url.trim().is_empty() {
            return Err(SousouError::Config(
                "关键词排名订单缺少投放链接，待补全创意后再审核".into(),
            ));
        }
        let now = Utc::now();
        let mut order = existing;
        order.review_note = note.trim().to_string();
        order.reviewed_at = Some(now);
        order.updated_at = Some(now);
        if approve {
            if order.kind == AD_KIND_KEYWORD_RANK {
                // 固定名次库存：直接激活订单，不创建通用竞价影子。
                order.status = AD_ORDER_ACTIVE.to_string();
                order.starts_at = Some(now);
                order.ends_at = Some(now + Duration::days(order.duration_days as i64));
                order.delivered_at = Some(now);
            } else if let Some(placement) = ad_placement_for_kind(&order.kind) {
                let keywords: Vec<String> = if order.keyword.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![order.keyword.trim().to_string()]
                };
                let bid_weight = (order.price_cents / (order.duration_days.max(1) as i64))
                    .clamp(1, i32::MAX as i64) as i32;
                let campaign_id = self.next_id.fetch_add(1, Ordering::Relaxed);
                self.ads.insert(
                    campaign_id,
                    AdCampaign {
                        id: campaign_id,
                        owner_tg_uid: order.owner_tg_uid,
                        advertiser: format!("UID:{}", order.owner_tg_uid),
                        placement: placement.to_string(),
                        keywords,
                        match_mode: order.match_mode.clone(),
                        title: order.title.clone(),
                        target_url: order.target_url.clone(),
                        is_nsfw: order.is_nsfw,
                        bid_cpm_cents: bid_weight,
                        daily_budget_cents: 0,
                        audit_status: "approved".to_string(),
                        is_active: true,
                        prepaid: true,
                        order_id: Some(order.id),
                        ..Default::default()
                    },
                );
                order.status = AD_ORDER_ACTIVE.to_string();
                order.starts_at = Some(now);
                order.ends_at = Some(now + Duration::days(order.duration_days as i64));
                order.delivered_at = Some(now);
            } else {
                order.status = AD_ORDER_DISPATCHING.to_string();
            }
        } else {
            order.status = AD_ORDER_REJECTED.to_string();
            order.refunded_at = Some(now);
            self.refund_ad_order_wallet(&order);
        }
        if let Some(row) = self.ad_orders.write().iter_mut().find(|o| o.id == id) {
            *row = order.clone();
        }
        Ok(Some(order))
    }

    async fn mark_ad_order_delivered(&self, id: i64, message_id: Option<i64>) -> Result<Option<AdOrder>> {
        let _guard = self.money_lock.lock();
        let mut rows = self.ad_orders.write();
        let Some(order) = rows.iter_mut().find(|o| o.id == id) else {
            return Ok(None);
        };
        if !order.is_external()
            || !matches!(order.status.as_str(), AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE)
        {
            return Err(SousouError::Config("只有待投放/投放异常的外部广告订单可以确认投放".into()));
        }
        let now = Utc::now();
        order.status = AD_ORDER_ACTIVE.to_string();
        order.starts_at = Some(now);
        order.ends_at = Some(now + Duration::days(order.duration_days as i64));
        order.delivered_at = Some(now);
        if message_id.is_some() {
            order.delivery_message_id = message_id;
        }
        order.delivery_error.clear();
        order.updated_at = Some(now);
        Ok(Some(order.clone()))
    }

    async fn mark_ad_order_delivery_issue(&self, id: i64, error: &str) -> Result<Option<AdOrder>> {
        let mut rows = self.ad_orders.write();
        let Some(order) = rows.iter_mut().find(|o| o.id == id) else {
            return Ok(None);
        };
        if !order.is_external()
            || !matches!(order.status.as_str(), AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE)
        {
            return Ok(None);
        }
        order.status = AD_ORDER_DELIVERY_ISSUE.to_string();
        order.delivery_error = error.trim().to_string();
        order.updated_at = Some(Utc::now());
        Ok(Some(order.clone()))
    }

    async fn refund_ad_order(&self, id: i64, note: &str) -> Result<Option<AdOrder>> {
        let _guard = self.money_lock.lock();
        let Some(existing) = self.ad_orders.read().iter().find(|o| o.id == id).cloned() else {
            return Ok(None);
        };
        if matches!(existing.status.as_str(), AD_ORDER_REFUNDED | AD_ORDER_REJECTED) {
            return Ok(Some(existing));
        }
        if matches!(existing.status.as_str(), AD_ORDER_ACTIVE | AD_ORDER_COMPLETED) {
            return Err(SousouError::Config("已开始投放的订单不能直接退款".into()));
        }
        if existing.status == AD_ORDER_PENDING_PAYMENT {
            return Err(SousouError::Config("未支付订单不能退款".into()));
        }
        let mut order = existing;
        order.status = AD_ORDER_REFUNDED.to_string();
        order.refunded_at = Some(Utc::now());
        order.updated_at = order.refunded_at;
        if !note.trim().is_empty() {
            order.review_note = note.trim().to_string();
        }
        self.refund_ad_order_wallet(&order);
        if let Some(row) = self.ad_orders.write().iter_mut().find(|o| o.id == id) {
            *row = order.clone();
        }
        Ok(Some(order))
    }

    async fn expire_ad_orders(&self, now: DateTime<Utc>) -> Result<u64> {
        let _guard = self.money_lock.lock();
        let mut expired_ids = Vec::new();
        {
            let mut rows = self.ad_orders.write();
            for order in rows.iter_mut() {
                if order.status == AD_ORDER_ACTIVE && order.ends_at.is_some_and(|e| e <= now) {
                    order.status = AD_ORDER_COMPLETED.to_string();
                    order.updated_at = Some(now);
                    expired_ids.push(order.id);
                }
            }
        }
        if !expired_ids.is_empty() {
            for mut ad in self.ads.iter_mut() {
                if ad.order_id.is_some_and(|oid| expired_ids.contains(&oid)) {
                    ad.is_active = false;
                }
            }
        }
        Ok(expired_ids.len() as u64)
    }

    async fn list_ads_admin(&self, audit_status: Option<&str>, limit: usize) -> Result<Vec<AdCampaign>> {
        let mut ads: Vec<AdCampaign> = self
            .ads
            .iter()
            .filter(|a| audit_status.map(|st| a.audit_status == st).unwrap_or(true))
            .map(|a| self.with_effective_spend(a.value()))
            .collect();
        ads.sort_by(|a, b| b.id.cmp(&a.id));
        ads.truncate(limit);
        Ok(ads)
    }

    async fn get_ad_campaign(&self, id: i64) -> Result<Option<AdCampaign>> {
        Ok(self.ads.get(&id).map(|a| self.with_effective_spend(a.value())))
    }

    async fn review_ad_campaign(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdCampaign>> {
        let Some(mut ad) = self.ads.get_mut(&id) else {
            return Ok(None);
        };
        ad.audit_status = if approve { "approved" } else { "rejected" }.to_string();
        ad.review_note = note.to_string();
        drop(ad);
        self.get_ad_campaign(id).await
    }

    async fn set_ad_active(&self, id: i64, active: bool) -> Result<Option<AdCampaign>> {
        let Some(mut ad) = self.ads.get_mut(&id) else {
            return Ok(None);
        };
        ad.is_active = active;
        drop(ad);
        self.get_ad_campaign(id).await
    }

}
