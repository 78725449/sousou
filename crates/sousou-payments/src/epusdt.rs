use crate::{
    PaymentNotification, PaymentOrderCreated, PaymentOrderRequest, PaymentProvider,
    ProviderOrderStatus,
};
use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Map, Number, Value};
use sha2::Sha256;
use sousou_core::{AppConfig, Result, SousouError};
use std::time::Duration;
use tracing::{info, warn};

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone)]
pub struct EpUsdtConfig {
    pub base_url: String,
    pub pid: String,
    pub secret_key: String,
    pub currency: String,
    pub token: String,
    pub network: String,
    pub notify_url: String,
    pub redirect_url: Option<String>,
    pub callback_version: i32,
    pub fiat_per_usd: f64,
}

#[derive(Debug, Deserialize)]
struct ApiEnvelope {
    status_code: i64,
    #[serde(default)]
    message: String,
    #[serde(default)]
    data: Value,
}

/// EPUSDT / GM Pay client. Only the GMPay JSON API (HMAC-SHA256) is used;
/// the legacy MD5 EPay API is intentionally not implemented.
pub struct EpUsdtProvider {
    http: reqwest::Client,
    cfg: EpUsdtConfig,
}

impl EpUsdtProvider {
    pub fn from_config(config: &AppConfig) -> Option<Self> {
        let base_url = config.epusdt_base_url.trim().trim_end_matches('/').to_string();
        let pid = config.epusdt_pid.trim().to_string();
        let secret_key = config.epusdt_secret_key.trim().to_string();
        if base_url.is_empty() || pid.is_empty() || secret_key.is_empty() {
            warn!(
                "EPUSDT is not configured (EPUSDT_BASE_URL / EPUSDT_PID / EPUSDT_SECRET_KEY); payments disabled"
            );
            return None;
        }
        let notify_url = config
            .epusdt_notify_url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .or_else(|| {
                config
                    .public_base_url
                    .as_ref()
                    .map(|base| format!("{}/api/payments/epusdt/notify", base.trim_end_matches('/')))
            })?;
        let cfg = EpUsdtConfig {
            base_url,
            pid,
            secret_key,
            currency: config.epusdt_currency.trim().to_ascii_lowercase(),
            token: config.epusdt_token.trim().to_ascii_lowercase(),
            network: config.epusdt_network.trim().to_ascii_lowercase(),
            notify_url,
            redirect_url: config.epusdt_redirect_url.clone().filter(|u| !u.trim().is_empty()),
            callback_version: config.epusdt_callback_version.max(1),
            fiat_per_usd: config.epusdt_fiat_per_usd.max(0.000001),
        };
        info!(
            base_url = cfg.base_url,
            currency = cfg.currency,
            token = cfg.token,
            network = cfg.network,
            "EPUSDT payment provider configured"
        );
        Self::from_settings(cfg).ok()
    }

    /// Build a provider from explicit settings (used by tests and future config UIs).
    pub fn from_settings(cfg: EpUsdtConfig) -> Result<Self> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        sousou_core::ensure_tls_provider();
        let http = reqwest::Client::builder()
            .user_agent("PJBL-epusdt/1.0")
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|e| SousouError::Internal(format!("EPUSDT HTTP client init failed: {e}")))?;
        Ok(Self { http, cfg })
    }

    pub fn config(&self) -> &EpUsdtConfig {
        &self.cfg
    }

    fn fiat_amount(&self, amount_cents: i64) -> f64 {
        round_money(amount_cents as f64 / 100.0 * self.cfg.fiat_per_usd)
    }

    async fn post_json(&self, path: &str, body: &Value) -> Result<Value> {
        let url = format!("{}{}", self.cfg.base_url, path);
        let resp = self
            .http
            .post(&url)
            .json(body)
            .send()
            .await
            .map_err(|e| SousouError::Internal(format!("EPUSDT request failed: {e}")))?;
        let http_status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| SousouError::Internal(format!("EPUSDT response read failed: {e}")))?;
        let envelope: ApiEnvelope = serde_json::from_str(&text)
            .map_err(|e| SousouError::Internal(format!("EPUSDT invalid response ({http_status}): {e}: {text}")))?;
        if envelope.status_code != 200 {
            return Err(SousouError::Internal(format!(
                "EPUSDT error {}: {}",
                envelope.status_code, envelope.message
            )));
        }
        Ok(envelope.data)
    }
}

#[async_trait]
impl PaymentProvider for EpUsdtProvider {
    fn id(&self) -> &'static str {
        "epusdt"
    }

    fn display_name(&self) -> &'static str {
        "EPUSDT / GM Pay"
    }

    fn currency(&self) -> &str {
        &self.cfg.currency
    }

    fn token(&self) -> &str {
        &self.cfg.token
    }

    fn network(&self) -> &str {
        &self.cfg.network
    }

    fn fiat_per_usd(&self) -> f64 {
        self.cfg.fiat_per_usd
    }

    async fn create_order(&self, req: &PaymentOrderRequest) -> Result<PaymentOrderCreated> {
        let amount = self.fiat_amount(req.amount_cents);
        if amount <= 0.0 {
            return Err(SousouError::Internal("payment amount must be positive".into()));
        }
        let mut params = Map::new();
        params.insert("pid".into(), Value::String(self.cfg.pid.clone()));
        params.insert("order_id".into(), Value::String(req.order_id.clone()));
        params.insert("currency".into(), Value::String(self.cfg.currency.clone()));
        params.insert("token".into(), Value::String(self.cfg.token.clone()));
        params.insert("network".into(), Value::String(self.cfg.network.clone()));
        params.insert(
            "amount".into(),
            Value::Number(Number::from_f64(amount).ok_or_else(|| SousouError::Internal("invalid amount".into()))?),
        );
        params.insert("notify_url".into(), Value::String(self.cfg.notify_url.clone()));
        params.insert("name".into(), Value::String(req.description.clone()));
        params.insert("callback_version".into(), Value::Number(Number::from(self.cfg.callback_version as i64)));
        if let Some(redirect) = &self.cfg.redirect_url {
            params.insert("redirect_url".into(), Value::String(redirect.clone()));
        }
        let signature = sign_params(&params, &self.cfg.secret_key)?;
        params.insert("signature".into(), Value::String(signature));

        let data = self
            .post_json(
                "/payments/gmpay/v1/order/create-transaction",
                &Value::Object(params),
            )
            .await?;
        let obj = data
            .as_object()
            .ok_or_else(|| SousouError::Internal("EPUSDT create response missing data".into()))?;
        let trade_id = string_field(obj, "trade_id")?;
        let payment_url = string_field(obj, "payment_url")?;
        let receive_address = obj.get("receive_address").and_then(Value::as_str).map(str::to_string);
        let actual_amount_usdt = number_field(obj, "actual_amount");
        let expires_at = obj
            .get("expiration_time")
            .and_then(Value::as_i64)
            .and_then(|ts| Utc.timestamp_opt(ts, 0).single());
        Ok(PaymentOrderCreated {
            trade_id,
            payment_url,
            receive_address,
            actual_amount_usdt,
            expires_at,
            raw: data,
        })
    }

    fn verify_notification(&self, body: &[u8]) -> Result<PaymentNotification> {
        let value: Value = serde_json::from_slice(body)
            .map_err(|e| SousouError::Internal(format!("EPUSDT callback is not valid JSON: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| SousouError::Internal("EPUSDT callback must be an object".into()))?;
        verify_signature(obj, &self.cfg.secret_key)?;
        let pid = string_field(obj, "pid")?;
        if pid != self.cfg.pid {
            return Err(SousouError::Internal("EPUSDT callback pid mismatch".into()));
        }
        let status = obj
            .get("status")
            .and_then(Value::as_i64)
            .ok_or_else(|| SousouError::Internal("EPUSDT callback missing status".into()))? as i32;
        let fiat_amount = number_field(obj, "amount")
            .ok_or_else(|| SousouError::Internal("EPUSDT callback missing amount".into()))?;
        let actual_amount = number_field(obj, "actual_amount").unwrap_or(fiat_amount);
        Ok(PaymentNotification {
            provider: self.id().to_string(),
            trade_id: string_field(obj, "trade_id")?,
            order_id: string_field(obj, "order_id")?,
            fiat_amount,
            actual_amount,
            token: string_field(obj, "token")?,
            network: obj.get("network").and_then(Value::as_str).map(str::to_string),
            block_transaction_id: obj
                .get("block_transaction_id")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
            status,
            pid,
            raw: value.clone(),
        })
    }

    async fn query_status(&self, trade_id: &str) -> Result<ProviderOrderStatus> {
        let url = format!("{}/pay/check-status/{}", self.cfg.base_url, trade_id);
        let resp = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| SousouError::Internal(format!("EPUSDT status request failed: {e}")))?;
        let text = resp
            .text()
            .await
            .map_err(|e| SousouError::Internal(format!("EPUSDT status read failed: {e}")))?;
        let envelope: ApiEnvelope = serde_json::from_str(&text)
            .map_err(|e| SousouError::Internal(format!("EPUSDT status response invalid: {e}: {text}")))?;
        if envelope.status_code != 200 {
            return Err(SousouError::Internal(format!(
                "EPUSDT status error {}: {}",
                envelope.status_code, envelope.message
            )));
        }
        let status = envelope
            .data
            .get("status")
            .and_then(Value::as_i64)
            .ok_or_else(|| SousouError::Internal("EPUSDT status response missing status".into()))?
            as i32;
        Ok(ProviderOrderStatus {
            raw_status: status,
            paid: status == 2,
        })
    }
}

/// Canonical string used by EPUSDT: non-empty fields except signature,
/// keys sorted by ASCII, joined as k=v with ampersands.
pub fn canonical_params(params: &Map<String, Value>) -> Result<String> {
    let mut parts: Vec<String> = Vec::new();
    for (key, value) in params {
        if key == "signature" {
            continue;
        }
        let Some(text) = value_to_string(value)? else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        parts.push(format!("{key}={text}"));
    }
    parts.sort();
    Ok(parts.join("&"))
}

pub fn sign_params(params: &Map<String, Value>, secret_key: &str) -> Result<String> {
    let canonical = canonical_params(params)?;
    let mut mac = HmacSha256::new_from_slice(secret_key.as_bytes())
        .map_err(|e| SousouError::Internal(format!("invalid payment secret: {e}")))?;
    mac.update(canonical.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

pub fn verify_signature(params: &Map<String, Value>, secret_key: &str) -> Result<()> {
    let signature = params
        .get("signature")
        .and_then(Value::as_str)
        .ok_or_else(|| SousouError::Internal("payment callback missing signature".into()))?;
    let provided = hex::decode(signature)
        .map_err(|_| SousouError::Internal("payment signature is not hex".into()))?;
    let canonical = canonical_params(params)?;
    let mut mac = HmacSha256::new_from_slice(secret_key.as_bytes())
        .map_err(|e| SousouError::Internal(format!("invalid payment secret: {e}")))?;
    mac.update(canonical.as_bytes());
    mac.verify_slice(&provided)
        .map_err(|_| SousouError::Internal("invalid payment signature".into()))
}

fn value_to_string(value: &Value) -> Result<Option<String>> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) if s.is_empty() => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        Value::Bool(b) => Ok(Some(b.to_string())),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Some(i.to_string()))
            } else if let Some(u) = n.as_u64() {
                Ok(Some(u.to_string()))
            } else if let Some(f) = n.as_f64() {
                Ok(Some(go_float(f)))
            } else {
                Err(SousouError::Internal("unsupported payment number".into()))
            }
        }
        _ => Err(SousouError::Internal("nested payment parameters are unsupported".into())),
    }
}

fn go_float(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let text = format!("{value}");
    if text == "-0" {
        return "0".to_string();
    }
    if text.contains('e') || text.contains('E') {
        let mut fixed = format!("{value:.12}");
        while fixed.ends_with('0') {
            fixed.pop();
        }
        if fixed.ends_with('.') {
            fixed.pop();
        }
        fixed
    } else {
        text
    }
}

fn string_field(obj: &Map<String, Value>, key: &str) -> Result<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| SousouError::Internal(format!("EPUSDT payload missing {key}")))
}

fn number_field(obj: &Map<String, Value>, key: &str) -> Option<f64> {
    let value = obj.get(key)?;
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<f64>().ok()))
}

fn round_money(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fixed_signature_vector_matches_gateway() {
        let mut params = Map::new();
        params.insert("signature".into(), json!("ignored"));
        params.insert("pid".into(), json!("1000"));
        params.insert("empty".into(), json!(""));
        params.insert("nil".into(), Value::Null);
        params.insert("name".into(), json!("VIP"));
        params.insert("amount".into(), json!(100));
        assert_eq!(
            sign_params(&params, "test-secret").unwrap(),
            "ced9141fab53a83d1178f903e7c22d8a2a7033520f31e319934e92455a008b6c"
        );
    }

    #[test]
    fn float_formatting_matches_go() {
        assert_eq!(go_float(100.0), "100");
        assert_eq!(go_float(14.2857), "14.2857");
        assert_eq!(go_float(0.15), "0.15");
        assert_eq!(go_float(-0.0), "0");
    }

    #[test]
    fn tampered_signature_is_rejected() {
        let mut params = Map::new();
        params.insert("pid".into(), json!("1000"));
        params.insert("name".into(), json!("VIP"));
        params.insert("amount".into(), json!(100));
        let signature = sign_params(&params, "test-secret").unwrap();
        params.insert("signature".into(), json!(signature));
        assert!(verify_signature(&params, "test-secret").is_ok());
        params.insert("amount".into(), json!(101));
        assert!(verify_signature(&params, "test-secret").is_err());
    }
}
