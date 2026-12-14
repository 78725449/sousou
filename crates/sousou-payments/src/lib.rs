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
        Some(Arc::new(Self { provider, storage, settings }))
    }

    pub fn provider(&self) -> &Arc<dyn PaymentProvider> {
        &self.provider
    }

    pub fn settings(&self) -> &PaymentSettings {
        &self.settings
    }

    pub async fn create_order(&self, tg_user_id: i64, amount_cents: i64) -> Result<PaymentOrder> {
        if amount_cents < self.settings.min_cents || amount_cents > self.settings.max_cents {
            return Err(SousouError::Internal(format!(
                "recharge amount must be between {} and {} cents",
                self.settings.min_cents, self.settings.max_cents
            )));
        }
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
        self.storage.create_payment_order(&order).await?;

        let req = PaymentOrderRequest {
            order_id: order_id.clone(),
            amount_cents,
            currency: self.provider.currency().to_string(),
            description: "PJBL advertising credit".to_string(),
        };
        match self.provider.create_order(&req).await {
            Ok(created) => {
                self.storage
                    .update_payment_order_created(
                        &order_id,
                        &created.trade_id,
                        &created.payment_url,
                        created.receive_address.as_deref(),
                        created.actual_amount_usdt,
                        created.expires_at,
                        &created.raw,
                    )
                    .await?;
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
        let tolerance = (expected_fiat * 0.01).max(0.01);
        if (notification.fiat_amount - expected_fiat).abs() > tolerance {
            return Err(SousouError::Internal(format!(
                "payment amount mismatch: got {}, expected {}",
                notification.fiat_amount, expected_fiat
            )));
        }
        let credit_cents = match self.settings.credit_mode {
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
}

fn generate_order_id() -> String {
    let stamp = Utc::now().timestamp();
    let rand = uuid::Uuid::new_v4().simple().to_string();
    format!("PJBL-{stamp}-{}", &rand[..8])
}

fn round_money(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
