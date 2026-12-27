//! PaymentService lifecycle tests with an in-memory store and a fake provider.
//! No external gateway or database is needed.

use sousou_core::{PaymentsStore, SettingsStore, WalletStore};
use async_trait::async_trait;
use chrono::{Duration, Utc};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use sousou_core::{PaymentOrder, Result, SousouError, StorageRepository};
use sousou_payments::{
    CreditMode, PaymentNotification, PaymentOrderCreated, PaymentOrderRequest, PaymentProvider, PaymentService,
    PaymentSettings, ProviderOrderStatus,
};
use sousou_storage::MemoryStorage;

struct FakeProvider {
    status: AtomicI32,
    expires_in_past: bool,
}

#[async_trait]
impl PaymentProvider for FakeProvider {
    fn id(&self) -> &'static str { "fake" }
    fn display_name(&self) -> &'static str { "Fake gateway" }
    fn currency(&self) -> &str { "usd" }
    fn token(&self) -> &str { "usdt" }
    fn network(&self) -> &str { "tron" }
    fn fiat_per_usd(&self) -> f64 { 1.0 }

    async fn create_order(&self, req: &PaymentOrderRequest) -> Result<PaymentOrderCreated> {
        Ok(PaymentOrderCreated {
            trade_id: format!("trade-{}", req.order_id),
            payment_url: format!("https://pay.example/{}", req.order_id),
            receive_address: None,
            actual_amount_usdt: Some(req.amount_cents as f64 / 100.0),
            expires_at: Some(if self.expires_in_past {
                Utc::now() - Duration::hours(1)
            } else {
                Utc::now() + Duration::minutes(30)
            }),
            raw: json!({ "fake": true }),
        })
    }

    fn verify_notification(&self, _body: &[u8]) -> Result<PaymentNotification> {
        Err(SousouError::Internal("not used in this test".into()))
    }

    async fn query_status(&self, _trade_id: &str) -> Result<ProviderOrderStatus> {
        let status = self.status.load(Ordering::Relaxed);
        Ok(ProviderOrderStatus { raw_status: status, paid: status == 2 })
    }
}

fn service(
    provider: Arc<FakeProvider>,
    storage: Arc<MemoryStorage>,
) -> Arc<PaymentService> {
    PaymentService::new(
        provider,
        storage,
        PaymentSettings {
            enabled: true,
            provider: "fake".into(),
            min_cents: 100,
            max_cents: 100_000,
            credit_mode: CreditMode::Actual,
        },
    )
}

fn provider(status: i32, expires_in_past: bool) -> Arc<FakeProvider> {
    Arc::new(FakeProvider { status: AtomicI32::new(status), expires_in_past })
}

async fn order_of(storage: &Arc<MemoryStorage>, id: &str) -> PaymentOrder {
    storage.get_payment_order_by_order_id(id).await.unwrap().unwrap()
}

#[tokio::test]
async fn reuses_pending_order_for_same_amount() {
    let storage = Arc::new(MemoryStorage::new());
    let svc = service(provider(1, false), storage.clone());
    let first = svc.create_order(42, 1000).await.unwrap();
    let second = svc.create_order(42, 1000).await.unwrap();
    assert_eq!(first.order_id, second.order_id);
    assert_eq!(storage.list_payment_orders(10).await.unwrap().len(), 1);
    // A different amount is a different order.
    let third = svc.create_order(42, 5000).await.unwrap();
    assert_ne!(first.order_id, third.order_id);
}

#[tokio::test]
async fn runtime_settings_gate_and_limit_orders() {
    let storage = Arc::new(MemoryStorage::new());
    let svc = service(provider(1, false), storage.clone());

    storage
        .put_setting("payment_channels", &json!({ "enabled": false }))
        .await
        .unwrap();
    assert!(svc.create_order(45, 1000).await.is_err());
    assert!(storage.list_payment_orders(10).await.unwrap().is_empty());

    storage
        .put_setting(
            "payment_channels",
            &json!({ "enabled": true, "min_cents": 500, "max_cents": 2000 }),
        )
        .await
        .unwrap();
    assert!(svc.create_order(45, 100).await.is_err());
    assert!(svc.create_order(45, 5000).await.is_err());
    let ok = svc.create_order(45, 1500).await.unwrap();
    assert_eq!(ok.amount_cents, 1500);
}

#[tokio::test]
async fn expires_past_deadline_and_allows_new_order() {
    let storage = Arc::new(MemoryStorage::new());
    let svc = service(provider(1, true), storage.clone());
    let first = svc.create_order(43, 1000).await.unwrap();
    assert_eq!(svc.expire_stale_orders().await.unwrap(), 1);
    assert_eq!(order_of(&storage, &first.order_id).await.status, "expired");
    assert!(storage.find_open_payment_order(43, "fake").await.unwrap().is_none());
    let second = svc.create_order(43, 1000).await.unwrap();
    assert_ne!(first.order_id, second.order_id);
}

#[tokio::test]
async fn reconciles_gateway_expiry() {
    let storage = Arc::new(MemoryStorage::new());
    let svc = service(provider(3, false), storage.clone());
    let order = svc.create_order(44, 1000).await.unwrap();
    assert_eq!(svc.sync_pending_orders().await.unwrap(), 1);
    assert_eq!(order_of(&storage, &order.order_id).await.status, "expired");
}

#[tokio::test]
async fn settlement_is_idempotent() {
    let storage = Arc::new(MemoryStorage::new());
    let svc = service(provider(1, false), storage.clone());
    let order = svc.create_order(45, 1000).await.unwrap();
    let trade_id = order.trade_id.clone().unwrap();
    let first = storage
        .settle_payment_order(&order.order_id, &trade_id, 1000, Some("tx-1"), "{}")
        .await
        .unwrap();
    assert_eq!(first.status, "paid");
    let second = storage
        .settle_payment_order(&order.order_id, &trade_id, 1000, Some("tx-1"), "{}")
        .await
        .unwrap();
    assert_eq!(second.status, "paid");
    let wallet = storage.get_wallet(45).await.unwrap();
    assert_eq!(wallet.ad_balance_cents, 1000);
    let txs = storage
        .list_wallet_transactions(Some(45), 100)
        .await
        .unwrap();
    assert_eq!(txs.len(), 1, "replayed settlement must not duplicate the ledger");
}
