//! Payment provider abstraction and the built-in EPUSDT (GM Pay) implementation.
//!
//! The rest of the application only depends on the `PaymentProvider` trait and
//! `PaymentService`; adding another gateway means implementing the trait, not
//! touching order storage, the admin routes or the bot.

pub mod epusdt;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sousou_core::{AppConfig, PaymentOrder, Result, SousouError, StorageRepository};
use std::sync::Arc;
use tokio::sync::watch;
use tokio::time::{interval, Duration};
use tracing::{info, warn};

pub use epusdt::EpUsdtProvider;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentOrderRequest {
    pub order_id: String,
    pub amount_cents: i64,
    pub currency: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentOrderCreated {
    pub trade_id: String,
    pub payment_url: String,
    pub receive_address: Option<String>,
    pub actual_amount_usdt: Option<f64>,
    pub expires_at: Option<DateTime<Utc>>,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentNotification {
    pub provider: String,
    pub trade_id: String,
    pub order_id: String,
    pub fiat_amount: f64,
    pub actual_amount: f64,
    pub token: String,
    pub network: Option<String>,
    pub block_transaction_id: Option<String>,
    pub status: i32,
    pub pid: String,
    pub raw: Value,
}

/// Provider-agnostic order status returned by a gateway query.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderOrderStatus {
    pub raw_status: i32,
    pub paid: bool,
}

#[async_trait]
pub trait PaymentProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    /// Fiat currency used when creating orders (e.g. usd or cny).
    fn currency(&self) -> &str;
    /// Crypto token used for settlement (e.g. usdt).
    fn token(&self) -> &str;
    /// Crypto network used for settlement (e.g. tron).
    fn network(&self) -> &str;
    /// How many units of `currency` equal one USDT for order creation.
    fn fiat_per_usd(&self) -> f64;

    async fn create_order(&self, req: &PaymentOrderRequest) -> Result<PaymentOrderCreated>;
    /// Verify a raw callback body. Implementations must verify the provider
    /// signature and reject duplicate or malformed payloads.
    fn verify_notification(&self, body: &[u8]) -> Result<PaymentNotification>;
    async fn query_status(&self, trade_id: &str) -> Result<ProviderOrderStatus>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreditMode {
    /// Credit the crypto amount actually received, expressed in USDT cents.
    Actual,
    /// Credit the fiat amount that was ordered, converted back to USD cents.
    Fiat,
}

#[derive(Debug, Clone)]
pub struct PaymentSettings {
    pub enabled: bool,
    pub provider: String,
    pub min_cents: i64,
    pub max_cents: i64,
    pub credit_mode: CreditMode,
}

impl PaymentSettings {
    pub fn from_config(cfg: &AppConfig) -> Self {
        let credit_mode = match cfg.payment_credit_mode.trim().to_ascii_lowercase().as_str() {
            "fiat" => CreditMode::Fiat,
            _ => CreditMode::Actual,
        };
        Self {
            enabled: true,
            provider: cfg.payment_provider.trim().to_ascii_lowercase(),
            min_cents: cfg.recharge_min_cents.max(1),
            max_cents: cfg.recharge_max_cents.max(cfg.recharge_min_cents.max(1)),
            credit_mode,
        }
    }
}

/// Orders + provider wiring shared by the HTTP admin and the Telegram bot.
pub struct PaymentService {
    provider: Arc<dyn PaymentProvider>,
    storage: Arc<dyn StorageRepository>,
    settings: PaymentSettings,
}

impl PaymentService {
    pub fn new(
        provider: Arc<dyn PaymentProvider>,
        storage: Arc<dyn StorageRepository>,
        settings: PaymentSettings,
    ) -> Arc<Self> {
        Arc::new(Self { provider, storage, settings })
    }

    pub fn from_config(config: &AppConfig, storage: Arc<dyn StorageRepository>) -> Option<Arc<Self>> {
        if !config.payments_enabled {
            info!("Payments disabled (PAYMENTS_ENABLED=false)");
            return None;
        }
        let provider: Arc<dyn PaymentProvider> = match config.payment_provider.trim().to_ascii_lowercase().as_str() {
            "epusdt" => match EpUsdtProvider::from_config(config) {
                Some(p) => Arc::new(p),
                None => return None,
            },
            other => {
                warn!("Unknown PAYMENT_PROVIDER '{other}'; payments disabled");
                return None;
            }
        };
        let settings = PaymentSettings::from_config(config);
        info!(
            provider = provider.id(),
            min_cents = settings.min_cents,
            max_cents = settings.max_cents,
            "Payment provider initialized"
        );
        Some(Self::new(provider, storage, settings))
    }

    pub fn provider(&self) -> &Arc<dyn PaymentProvider> {
        &self.provider
    }

    pub fn settings(&self) -> &PaymentSettings {
        &self.settings
    }

    async fn effective_settings(&self) -> PaymentSettings {
        let mut settings = self.settings.clone();
        let Ok(Some(stored)) = self.storage.get_setting("payment_channels").await else {
            return settings;
        };
        if let Some(enabled) = stored.get("enabled").and_then(Value::as_bool) {
            settings.enabled = enabled;
        }
        if let Some(min) = stored.get("min_cents").and_then(Value::as_i64) {
            settings.min_cents = min.max(1);
        }
        if let Some(max) = stored.get("max_cents").and_then(Value::as_i64) {
            settings.max_cents = max.max(settings.min_cents);
        }
        if let Some(mode) = stored.get("credit_mode").and_then(Value::as_str) {
            settings.credit_mode = if mode.eq_ignore_ascii_case("fiat") {
                CreditMode::Fiat
            } else {
                CreditMode::Actual
            };
        }
        settings
    }

    pub async fn create_order(&self, tg_user_id: i64, amount_cents: i64) -> Result<PaymentOrder> {
        let settings = self.effective_settings().await;
        if !settings.enabled {
            return Err(SousouError::Internal("payment channel is disabled".into()));
        }
        if amount_cents < settings.min_cents || amount_cents > settings.max_cents {
            return Err(SousouError::Internal(format!(
                "recharge amount must be between {} and {} cents",
                settings.min_cents, settings.max_cents
            )));
        }
        if let Some(existing) = self
            .storage
            .find_open_payment_order(tg_user_id, self.provider.id())
            .await?
        {
            if existing.amount_cents == amount_cents && existing.payment_url.is_some() {
                info!(
                    order_id = existing.order_id,
                    "Reusing pending payment order"
                );
                return Ok(existing);
            }
        }
        // X-14：上面的「先查后建」在并发双击下会两边都查到「没有 open 单」，于是各建一单。
        // 真正防线是数据库：migration 0064 给 payment_orders 加了 partial unique index
        // `(tg_user_id, provider, amount_cents) WHERE status IN ('created','pending')
        //  AND payment_url IS NOT NULL`，同一用户同一渠道同一金额只允许一个 open 单。
        // 冲突（另一个请求先写成功了）时重读 open 单并返回既有单，避免用户拿到两个支付链接。
        let order_id = generate_order_id();
        let now = Utc::now();
        let fiat_per_usd = self.provider.fiat_per_usd().max(0.000001);
        let fiat_amount = round_money(amount_cents as f64 / 100.0 * fiat_per_usd);
        let order = PaymentOrder {
            order_id: order_id.clone(),
            tg_user_id,
            provider: self.provider.id().to_string(),
            amount_cents,
            fiat_currency: self.provider.currency().to_string(),
            fiat_amount,
            token: self.provider.token().to_string(),
            network: self.provider.network().to_string(),
            trade_id: None,
            payment_url: None,
            receive_address: None,
            block_transaction_id: None,
            status: "created".to_string(),
            paid_cents: 0,
            error: None,
            raw_create: None,
            raw_callback: None,
            created_at: now,
            expires_at: None,
            paid_at: None,
        };
        if let Err(e) = self.storage.create_payment_order(&order).await {
            // X-14：主 INSERT 也可能撞上 0064 的 partial unique index（gateway 已回填 live 的行
            // 会被算进 open 集）。与上面一致：重读既有 open 单，有就直接复用。
            if let Some(existing) = self
                .storage
                .find_open_payment_order(tg_user_id, self.provider.id())
                .await?
            {
                if existing.amount_cents == amount_cents && existing.payment_url.is_some() {
                    info!(
                        order_id = existing.order_id,
                        "Concurrent order create: reusing the winner's open order (insert)"
                    );
                    return Ok(existing);
                }
            }
            return Err(e);
        }

        let req = PaymentOrderRequest {
            order_id: order_id.clone(),
            amount_cents,
            currency: self.provider.currency().to_string(),
            description: "PJBL advertising credit".to_string(),
        };
        match self.provider.create_order(&req).await {
            Ok(created) => {
                if let Err(e) = self
                    .storage
                    .update_payment_order_created(&sousou_core::PaymentOrderCreation {
                        order_id: &order_id,
                        trade_id: &created.trade_id,
                        payment_url: &created.payment_url,
                        receive_address: created.receive_address.as_deref(),
                        actual_amount_usdt: created.actual_amount_usdt,
                        expires_at: created.expires_at,
                        raw: &created.raw,
                    })
                    .await
                {
                    // X-14：回填 payment_url 时撞上 0064 的 partial unique index（另一个并发
                    // 请求已经先一步把同一 (user, provider, amount) 的 open 单变成「有链接」）。
                    // 把自己这张占位单标失败（释放唯一键）并返回既有单，用户只看到一个支付链接。
                    let _ = self.storage.fail_payment_order(&order_id, &e.to_string()).await;
                    if let Some(existing) = self
                        .storage
                        .find_open_payment_order(tg_user_id, self.provider.id())
                        .await?
                    {
                        info!(
                            order_id = existing.order_id,
                            "Concurrent order create: reusing the winner's open order"
                        );
                        return Ok(existing);
                    }
                    return Err(e);
                }
                let mut updated = order;
                updated.trade_id = Some(created.trade_id);
                updated.payment_url = Some(created.payment_url);
                updated.receive_address = created.receive_address;
                updated.status = "pending".to_string();
                updated.expires_at = created.expires_at;
                updated.raw_create = Some(created.raw);
                Ok(updated)
            }
            Err(e) => {
                let _ = self.storage.fail_payment_order(&order_id, &e.to_string()).await;
                Err(e)
            }
        }
    }

    pub async fn handle_notification(&self, provider_id: &str, body: &[u8]) -> Result<PaymentOrder> {
        if provider_id != self.provider.id() {
            return Err(SousouError::Internal(format!(
                "notification provider mismatch: {provider_id}"
            )));
        }
        let notification = self.provider.verify_notification(body)?;
        if notification.status != 2 {
            return Err(SousouError::Internal(format!(
                "payment not successful (status={})",
                notification.status
            )));
        }
        let order = self
            .storage
            .get_payment_order_by_order_id(&notification.order_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("payment order {}", notification.order_id)))?;
        if order.provider != self.provider.id() {
            return Err(SousouError::Internal("payment provider mismatch".into()));
        }
        if order.status == "paid" {
            return Ok(order);
        }
        if let Some(trade_id) = &order.trade_id {
            if trade_id != &notification.trade_id {
                return Err(SousouError::Internal("payment trade_id mismatch".into()));
            }
        }
        if !notification.token.eq_ignore_ascii_case(&order.token) {
            return Err(SousouError::Internal("payment token mismatch".into()));
        }
        if let Some(network) = &notification.network {
            if !network.eq_ignore_ascii_case(&order.network) {
                return Err(SousouError::Internal("payment network mismatch".into()));
            }
        }
        let fiat_per_usd = self.provider.fiat_per_usd().max(0.000001);
        let expected_fiat = round_money(order.amount_cents as f64 / 100.0 * fiat_per_usd);
        if !fiat_amount_matches(expected_fiat, notification.fiat_amount) {
            return Err(SousouError::Internal(format!(
                "payment amount mismatch: got {}, expected {}",
                notification.fiat_amount, expected_fiat
            )));
        }
        let settings = self.effective_settings().await;
        let credit_cents = match settings.credit_mode {
            CreditMode::Actual if notification.actual_amount > 0.0 => {
                (notification.actual_amount * 100.0).round() as i64
            }
            _ => (notification.fiat_amount / fiat_per_usd * 100.0).round() as i64,
        };
        if credit_cents <= 0 {
            return Err(SousouError::Internal("payment credit amount is not positive".into()));
        }
        let raw = serde_json::to_string(&notification.raw).unwrap_or_default();
        self.storage
            .settle_payment_order(
                &notification.order_id,
                &notification.trade_id,
                credit_cents,
                notification.block_transaction_id.as_deref(),
                &raw,
            )
            .await?;
        self.storage
            .get_payment_order_by_order_id(&notification.order_id)
            .await?
            .ok_or_else(|| SousouError::NotFound(format!("payment order {}", notification.order_id)))
    }

    pub async fn get_order(&self, order_id: &str) -> Result<Option<PaymentOrder>> {
        self.storage.get_payment_order_by_order_id(order_id).await
    }

    /// Mark expired orders and return how many changed.
    pub async fn expire_stale_orders(&self) -> Result<usize> {
        let n = self.storage.expire_stale_payment_orders().await?;
        if n > 0 {
            info!(count = n, "Expired stale payment orders");
        }
        Ok(n)
    }

    /// Ask the gateway about pending orders. Only expiry is applied automatically;
    /// a paid status without a callback is logged (settling needs the signed payload).
    pub async fn sync_pending_orders(&self) -> Result<usize> {
        let pending = self.storage.list_pending_payment_orders(50).await?;
        let mut expired = 0usize;
        for order in pending {
            let Some(trade_id) = &order.trade_id else { continue };
            match self.provider.query_status(trade_id).await {
                Ok(status) if status.raw_status == 3 => {
                    self.storage.mark_payment_order_expired(&order.order_id).await?;
                    expired += 1;
                    info!(order_id = order.order_id, "Payment order expired at gateway");
                }
                Ok(status) if status.raw_status == 2 => {
                    warn!(
                        order_id = order.order_id,
                        trade_id,
                        "Gateway reports paid but no callback was received; order left pending for manual review"
                    );
                }
                Ok(_) => {}
                Err(e) => warn!(order_id = order.order_id, "Payment status query failed: {e}"),
            }
        }
        Ok(expired)
    }

    /// Background maintenance: expire deadlines and reconcile pending orders every minute.
    pub fn spawn_maintenance(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let service = self.clone();
        tokio::spawn(async move {
            let mut ticker = interval(Duration::from_secs(60));
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = ticker.tick() => {
                        let _ = service.expire_stale_orders().await;
                        let _ = service.sync_pending_orders().await;
                    }
                }
            }
        });
    }
}

fn generate_order_id() -> String {
    let stamp = Utc::now().timestamp();
    let rand = uuid::Uuid::new_v4().simple().to_string();
    format!("PJBL-{stamp}-{}", &rand[..8])
}

fn round_money(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// EPUSDT fiat amount must match the order within one cent. Do not use a
/// percentage tolerance: $1000 with 1% would accept a $10 underpayment.
fn fiat_amount_matches(expected: f64, actual: f64) -> bool {
    (expected - actual).abs() <= 0.011
}

#[cfg(test)]
mod tests {
    use super::fiat_amount_matches;

    #[test]
    fn fiat_amount_tolerance_is_one_cent() {
        assert!(fiat_amount_matches(10.0, 10.0));
        assert!(fiat_amount_matches(10.0, 10.01));
        assert!(!fiat_amount_matches(10.0, 10.02));
        assert!(!fiat_amount_matches(1000.0, 999.0));
    }
}
