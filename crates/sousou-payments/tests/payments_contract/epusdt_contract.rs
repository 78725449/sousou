//! Contract test against a local GM Pay mock: no real payment gateway is called.
//! It verifies request signing, response parsing and callback verification.

use axum::{routing::post, Json, Router};
use serde_json::{json, Map, Value};
use sousou_payments::epusdt::{sign_params, verify_signature, EpUsdtConfig, EpUsdtProvider};
use sousou_payments::{PaymentOrderRequest, PaymentProvider};
use tokio::net::TcpListener;

async fn mock_create(Json(body): Json<Value>) -> Json<Value> {
    let map = body.as_object().expect("object body");
    assert!(verify_signature(map, "test-secret").is_ok(), "bad request signature");
    let order_id = map.get("order_id").and_then(Value::as_str).expect("order_id");
    Json(json!({
        "status_code": 200,
        "message": "success",
        "request_id": "mock",
        "data": {
            "trade_id": format!("mock-{order_id}"),
            "order_id": order_id,
            "amount": map.get("amount").cloned().unwrap_or(json!(0)),
            "currency": "usd",
            "actual_amount": map.get("amount").cloned().unwrap_or(json!(0)),
            "receive_address": "TMockTronAddress000000000000000000",
            "token": "USDT",
            "status": 1,
            "expiration_time": 2000000000,
            "payment_url": format!("https://pay.example/{order_id}")
        }
    }))
}

fn provider(base_url: String) -> EpUsdtProvider {
    EpUsdtProvider::from_settings(EpUsdtConfig {
        base_url,
        pid: "1000".into(),
        secret_key: "test-secret".into(),
        currency: "usd".into(),
        token: "usdt".into(),
        network: "tron".into(),
        notify_url: "http://127.0.0.1/notify".into(),
        redirect_url: None,
        callback_version: 2,
        fiat_per_usd: 1.0,
    })
    .unwrap()
}

#[tokio::test]
async fn creates_order_against_gmpay_contract() {
    let app = Router::new().route(
        "/payments/gmpay/v1/order/create-transaction",
        post(mock_create),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let provider = provider(format!("http://{addr}"));
    let created = provider
        .create_order(&PaymentOrderRequest {
            order_id: "ORD-CONTRACT-1".into(),
            amount_cents: 1000,
            currency: "usd".into(),
            description: "contract test".into(),
        })
        .await
        .unwrap();
    assert_eq!(created.trade_id, "mock-ORD-CONTRACT-1");
    assert_eq!(created.payment_url, "https://pay.example/ORD-CONTRACT-1");
    assert_eq!(created.actual_amount_usdt, Some(10.0));
}

#[test]
fn verifies_signed_callback_contract() {
    let provider = provider("http://127.0.0.1:1".into());
    let mut map = Map::new();
    map.insert("pid".into(), json!("1000"));
    map.insert("trade_id".into(), json!("mock-1"));
    map.insert("order_id".into(), json!("ORD-1"));
    map.insert("amount".into(), json!(10.0));
    map.insert("actual_amount".into(), json!(10.0));
    map.insert("receive_address".into(), json!("TMock"));
    map.insert("token".into(), json!("USDT"));
    map.insert("block_transaction_id".into(), json!("tx-1"));
    map.insert("status".into(), json!(2));
    map.insert("network".into(), json!("tron"));
    let signature = sign_params(&map, "test-secret").unwrap();
    map.insert("signature".into(), json!(signature));
    let body = serde_json::to_vec(&Value::Object(map)).unwrap();
    let notification = provider.verify_notification(&body).unwrap();
    assert_eq!(notification.order_id, "ORD-1");
    assert_eq!(notification.trade_id, "mock-1");
    assert_eq!(notification.status, 2);
    assert_eq!(notification.fiat_amount, 10.0);
    assert_eq!(notification.network.as_deref(), Some("tron"));
}
