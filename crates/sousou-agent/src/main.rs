//! Sousou low-spec collection agent (P3).
//!
//! Pulls crawl tasks with leases from the coordinator, verifies the public t.me card
//! with a plain HTTPS GET, and reports the outcome. It depends only on
//! `sousou-core + reqwest + serde + tokio` (no axum / tantivy / qdrant / fastembed /
//! onnx), so it can run on 1C/512M boxes, ARM routers and old phones.

use std::time::Duration;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let _ = sousou_bootstrap::ensure_tls_provider();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let coordinator = std::env::var("COORDINATOR_URL").unwrap_or_else(|_| "http://127.0.0.1:8088".to_string());
    let base = coordinator.trim_end_matches('/').to_string();
    let node_id = std::env::var("AGENT_NODE_ID").unwrap_or_else(|_| format!("agent-{}", std::process::id()));
    let caps: Vec<String> = std::env::var("AGENT_CAPABILITIES")
        .unwrap_or_else(|_| "tme_resolve".to_string())
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build()?;

    tracing::info!(node_id = %node_id, coordinator = %base, "sousou-agent starting");
    let mut last_heartbeat: Option<std::time::Instant> = None;
    loop {
        if last_heartbeat.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
            let _ = http
                .post(format!("{base}/api/agent/heartbeat"))
                .json(&serde_json::json!({ "node_id": node_id, "capabilities": caps }))
                .send()
                .await;
            last_heartbeat = Some(std::time::Instant::now());
        }

        let claim = http
            .post(format!("{base}/api/agent/tasks/claim"))
            .json(&serde_json::json!({ "node_id": node_id, "lease_secs": 300 }))
            .send()
            .await;
        let claim: serde_json::Value = match claim {
            Ok(r) => r.json().await.unwrap_or(serde_json::Value::Null),
            Err(_) => serde_json::Value::Null,
        };
        let Some(task) = claim.get("task").filter(|t| !t.is_null()) else {
            tokio::time::sleep(Duration::from_secs(3)).await;
            continue;
        };
        let id = task.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let target = task.get("target").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (state, reason) = resolve_target(&http, &target).await;
        let _ = http
            .post(format!("{base}/api/agent/tasks/{id}/complete"))
            .json(&serde_json::json!({ "node_id": node_id, "state": state, "reason": reason }))
            .send()
            .await;
        tracing::info!(task_id = id, target = %target, state, "task finished");
    }
}

/// Lightweight existence check: the public t.me card renders `.tgme_page_title`.
/// Full peer enrichment (member counts, numeric chat_id) stays server-side.
async fn resolve_target(http: &reqwest::Client, target: &str) -> (&'static str, String) {
    let username = target
        .trim()
        .trim_start_matches('@')
        .trim_start_matches("https://t.me/")
        .trim_start_matches("t.me/");
    if username.is_empty() || username.contains('/') {
        return ("failed", "unsupported target".to_string());
    }
    match http.get(format!("https://t.me/{username}")).send().await {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(html) if html.contains("tgme_page_title") => ("indexed", String::new()),
            Ok(_) => ("failed", "no t.me card title".to_string()),
            Err(e) => ("failed", e.to_string()),
        },
        Ok(resp) => ("failed", format!("http {}", resp.status())),
        Err(e) => ("failed", e.to_string()),
    }
}
