//! `ads::orders` 域（MemoryStorage）—— 从 memory.rs 按域拆出，机械切分未改方法体。

use super::super::*;

#[async_trait]
impl AdsOrdersStore for MemoryStorage {
    async fn create_ad_order(&self, owner_tg_uid: i64, draft: &AdOrderDraft) -> Result<AdOrder> {
        if owner_tg_uid <= 0 {
            return Err(SousouError::Config("ad_order: 用户无效".into()));
        }
        let _guard = self.money_lock.lock();
        let slot = self
            .ad_slots
            .read()
            .iter()
            .find(|s| s.id == draft.slot_id)
            .cloned()
            .ok_or_else(|| SousouError::NotFound(format!("ad slot #{}", draft.slot_id)))?;
        let request_key = draft.request_key.trim().to_string();
        if !request_key.is_empty() {
            if let Some(existing) = self
                .ad_orders
                .read()
                .iter()
                .find(|o| o.owner_tg_uid == owner_tg_uid && o.request_key == request_key)
            {
                return Ok(existing.clone());
            }
        }
        if !slot.enabled {
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        validate_ad_order_draft(&slot, draft)?;
        let keyword = normalize_keyword(&draft.keyword);
        let target_chat = if !ad_kind_is_external(&slot.kind) {
            String::new()
        } else if draft.target_chat.trim().is_empty() {
            slot.target_chat.trim().to_string()
        } else {
            draft.target_chat.trim().to_string()
        };
        let now = Utc::now();
        let is_keyword_rank = slot.kind == AD_KIND_KEYWORD_RANK;
        let rank_position = if is_keyword_rank { draft.rank_position } else { None };
        let unit_price = if let Some(rank) = rank_position {
            draft
                .quoted_price_cents
                .or_else(|| keyword_rank_price_cents(&slot, rank))
                .ok_or_else(|| SousouError::Config("ad_order: 关键词排名价格未配置".into()))?
        } else {
            slot.price_cents
        };
        if is_keyword_rank {
            let rank = rank_position.unwrap_or(0);
            let occupied = self.ad_orders.read().iter().any(|o| {
                o.kind == AD_KIND_KEYWORD_RANK
                    && o.keyword.eq_ignore_ascii_case(&keyword)
                    && o.rank_position == Some(rank)
                    && (o.status == AD_ORDER_PENDING_REVIEW
                        || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
            });
            if occupied {
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped = ad_capacity_scoped_by_keyword(&slot.kind, &keyword);
            let live_count = self
                .ad_orders
                .read()
                .iter()
                .filter(|o| {
                    o.slot_id == slot.id
                        && (!scoped || o.keyword.eq_ignore_ascii_case(&keyword))
                        && (matches!(
                            o.status.as_str(),
                            AD_ORDER_PENDING_REVIEW | AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE
                        ) || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
                })
                .count();
            if live_count >= slot.capacity as usize {
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }
        let id = self.ad_orders.read().iter().map(|o| o.id).max().unwrap_or(0) + 1;
        // 创建订单只快照价格与规则，不扣款、不占名额；支付在 pay_ad_order 中统一完成。
        let pending_status = if unit_price > 0 {
            AD_ORDER_PENDING_PAYMENT
        } else {
            AD_ORDER_PENDING_REVIEW
        };
        let quote_expires_at = if is_keyword_rank {
            Some(now + Duration::hours(AD_KEYWORD_QUOTE_TTL_HOURS))
        } else {
            None
        };
        let order = AdOrder {
            id,
            owner_tg_uid,
            slot_id: slot.id,
            request_key,
            slot_name: slot.name.clone(),
            kind: slot.kind.clone(),
            price_cents: unit_price,
            duration_days: slot.duration_days,
            target_chat,
            rank_position,
            quote_expires_at,
            quote_snapshot: draft
                .quote_snapshot
                .clone()
                .unwrap_or_else(|| serde_json::json!({})),
            title: draft.title.trim().to_string(),
            target_url: draft.target_url.trim().to_string(),
            keyword,
            content: draft.content.trim().to_string(),
            match_mode: if draft.match_mode.trim().is_empty() {
                "broad".to_string()
            } else {
                draft.match_mode.trim().to_string()
            },
            is_nsfw: draft.is_nsfw,
            revenue_share_bps: slot.revenue_share_bps,
            status: pending_status.to_string(),
            review_note: String::new(),
            reviewed_at: None,
            starts_at: None,
            ends_at: None,
            delivered_at: None,
            delivery_message_id: None,
            delivery_error: String::new(),
            refunded_at: None,
            created_at: Some(now),
            updated_at: Some(now),
        };
        self.ad_orders.write().push(order.clone());
        Ok(order)
    }

    async fn pay_ad_order(&self, id: i64, owner_tg_uid: i64) -> Result<AdOrder> {
        let _guard = self.money_lock.lock();
        let Some(mut order) = self.ad_orders.read().iter().find(|o| o.id == id).cloned() else {
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        };
        if order.owner_tg_uid != owner_tg_uid {
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        }
        // 幂等：已支付或已终结的订单重复点击直接返回原状态，不重复扣款。
        if order.status != AD_ORDER_PENDING_PAYMENT {
            return Ok(order);
        }
        let slot = self
            .ad_slots
            .read()
            .iter()
            .find(|s| s.id == order.slot_id)
            .cloned()
            .ok_or_else(|| SousouError::NotFound(format!("ad slot #{}", order.slot_id)))?;
        if !slot.enabled {
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        let now = Utc::now();
        if order.kind == AD_KIND_KEYWORD_RANK {
            let rank = order.rank_position.unwrap_or(0);
            let occupied = self.ad_orders.read().iter().any(|o| {
                o.id != order.id
                    && o.kind == AD_KIND_KEYWORD_RANK
                    && o.keyword.eq_ignore_ascii_case(&order.keyword)
                    && o.rank_position == Some(rank)
                    && (o.status == AD_ORDER_PENDING_REVIEW
                        || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
            });
            if occupied {
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped = ad_capacity_scoped_by_keyword(&slot.kind, &order.keyword);
            let live_count = self
                .ad_orders
                .read()
                .iter()
                .filter(|o| {
                    o.id != order.id
                        && o.slot_id == slot.id
                        && (!scoped || o.keyword.eq_ignore_ascii_case(&order.keyword))
                        && (matches!(
                            o.status.as_str(),
                            AD_ORDER_PENDING_REVIEW | AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE
                        ) || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
                })
                .count();
            if live_count >= slot.capacity as usize {
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }
        if order.price_cents > 0 {
            let available = self
                .wallets
                .get(&owner_tg_uid)
                .map(|w| w.ad_balance_cents)
                .unwrap_or(0);
            if available < order.price_cents {
                return Err(SousouError::InsufficientBalance {
                    required: order.price_cents,
                    available,
                });
            }
            self.wallet_mut(owner_tg_uid).ad_balance_cents -= order.price_cents;
            let memo = format!("购买广告位 {} #{}", order.slot_name, order.id);
            if !self.push_ledger(
                &format!("adorder:{}:pay", order.id),
                owner_tg_uid,
                "ad_purchase",
                BalanceKind::Ad,
                -order.price_cents,
                &memo,
            ) {
                self.wallet_mut(owner_tg_uid).ad_balance_cents += order.price_cents;
                return Err(SousouError::Internal("重复的广告订单支付键".into()));
            }
        }
        order.status = AD_ORDER_PENDING_REVIEW.to_string();
        order.updated_at = Some(now);
        if let Some(row) = self.ad_orders.write().iter_mut().find(|o| o.id == id) {
            *row = order.clone();
        }
        Ok(order)
    }

    async fn get_ad_order(&self, id: i64) -> Result<Option<AdOrder>> {
        Ok(self.ad_orders.read().iter().find(|o| o.id == id).cloned())
    }

    async fn update_ad_order_creative(
        &self,
        id: i64,
        owner_tg_uid: i64,
        title: &str,
        target_url: &str,
        content: &str,
    ) -> Result<Option<AdOrder>> {
        validate_ad_order_creative(title, target_url, content)?;
        let mut rows = self.ad_orders.write();
        let Some(order) = rows.iter_mut().find(|o| o.id == id) else {
            return Ok(None);
        };
        if order.owner_tg_uid != owner_tg_uid {
            return Ok(None);
        }
        if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
            return Err(SousouError::Config(
                "订单已进入投放或终结，不能修改创意".into(),
            ));
        }
        order.title = title.trim().to_string();
        order.target_url = target_url.trim().to_string();
        order.content = content.trim().to_string();
        order.updated_at = Some(Utc::now());
        let updated = order.clone();
        drop(rows);
        Ok(Some(updated))
    }

    async fn list_ad_orders(
        &self,
        status: Option<&str>,
        owner_tg_uid: Option<i64>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let status = status.map(str::trim).filter(|s| !s.is_empty());
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| status.is_none_or(|s| o.status == s))
            .filter(|o| owner_tg_uid.is_none_or(|u| o.owner_tg_uid == u))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

    async fn list_ad_orders_for_keyword(
        &self,
        kind: &str,
        keyword: &str,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let needle = normalize_keyword(keyword);
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.kind == kind && normalize_keyword(&o.keyword) == needle)
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

    async fn list_active_keyword_rank_orders(
        &self,
        keyword: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let needle = normalize_keyword(keyword);
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| {
                o.kind == AD_KIND_KEYWORD_RANK
                    && normalize_keyword(&o.keyword) == needle
                    && o.status == AD_ORDER_ACTIVE
                    && o.starts_at.is_none_or(|s| s <= now)
                    && o.ends_at.is_some_and(|e| e > now)
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            a.rank_position
                .unwrap_or(i32::MAX)
                .cmp(&b.rank_position.unwrap_or(i32::MAX))
                .then(a.id.cmp(&b.id))
        });
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

    async fn list_active_keyword_rank_candidates(
        &self,
        query: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let query_norm = normalize_keyword(query);
        if query_norm.is_empty() {
            return Ok(Vec::new());
        }
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| {
                let kw = normalize_keyword(&o.keyword);
                o.kind == AD_KIND_KEYWORD_RANK
                    && o.status == AD_ORDER_ACTIVE
                    && o.starts_at.is_none_or(|s| s <= now)
                    && o.ends_at.is_some_and(|e| e > now)
                    && !kw.is_empty()
                    && (kw == query_norm || query_norm.contains(&kw))
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let ka = normalize_keyword(&a.keyword);
            let kb = normalize_keyword(&b.keyword);
            (kb == query_norm)
                .cmp(&(ka == query_norm))
                .then(kb.chars().count().cmp(&ka.chars().count()))
                .then(
                    a.rank_position
                        .unwrap_or(i32::MAX)
                        .cmp(&b.rank_position.unwrap_or(i32::MAX)),
                )
                .then(a.id.cmp(&b.id))
        });
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

}
