//! RI-02：来源适配器熔断隔离、单探针恢复与采集轮次 skipped 口径。

use async_trait::async_trait;
use serde_json::Value;
use sousou_core::*;
use sousou_crawler::{
    run_discovery_cycle, DiscoverySourceEntry, DiscoverySourcesConfig,
};
use sousou_storage::MemoryStorage;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

struct ToggleSource {
    kind: CrawlSource,
    healthy: AtomicBool,
    calls: AtomicUsize,
}

impl ToggleSource {
    fn new(kind: CrawlSource, healthy: bool) -> Self {
        Self {
            kind,
            healthy: AtomicBool::new(healthy),
            calls: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl SourceAdapter for ToggleSource {
    fn kind(&self) -> CrawlSource {
        self.kind.clone()
    }

    async fn discover(&self, request: &DiscoveryRequest) -> Result<Vec<DiscoveryLink>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.healthy.load(Ordering::SeqCst) {
            return Err(SousouError::Crawler(format!(
                "{} upstream down",
                self.kind.code()
            )));
        }
        Ok(vec![DiscoveryLink::candidate(
            request.query.clone(),
            self.kind.clone(),
            request.provider_or("fake"),
            "found_chan",
            "Found Channel",
            0,
            "channel",
        )])
    }
}

fn entry(kind: CrawlSource, provider: &str, target: &str) -> DiscoverySourceEntry {
    DiscoverySourceEntry {
        kind,
        provider: provider.into(),
        target: target.into(),
        enabled: true,
        options: Value::Null,
    }
}

#[tokio::test]
async fn discovery_cycle_skips_open_circuit_but_other_adapters_still_succeed() {
    let storage = Arc::new(MemoryStorage::new());
    let bad = Arc::new(ToggleSource::new(CrawlSource::SearchGroup, false));
    let good = Arc::new(ToggleSource::new(CrawlSource::ThirdPartyBot, true));
    let mut registry = SourceRegistry::new();
    registry.register(bad.clone());
    registry.register(good.clone());
    let registry = registry.with_health(
        storage.clone(),
        "node-a",
        AdapterHealthPolicy {
            failure_threshold: 1,
            cooldown_secs: 300,
            probe_lease_secs: 30,
        },
    );
    let config = DiscoverySourcesConfig {
        enabled: true,
        seed_keywords: vec!["circuit-breaker".into()],
        auto_harvest: false,
        sources: vec![
            entry(CrawlSource::SearchGroup, "search_group_a", "@a"),
            entry(CrawlSource::SearchGroup, "search_group_b", "@b"),
            entry(CrawlSource::ThirdPartyBot, "bot_c", "@c"),
        ],
        ..Default::default()
    };

    let summary = run_discovery_cycle(storage.as_ref(), &registry, &config, None)
        .await
        .unwrap();
    assert_eq!(summary.keywords, 1);
    assert_eq!(summary.adapters, 3);
    assert_eq!(summary.errors, 1, "only the real first failure is an error");
    assert_eq!(summary.skipped, 1, "second call to the open adapter is skipped");
    assert_eq!(summary.discovered, 1);
    assert_eq!(summary.recorded, 1);
    assert_eq!(bad.calls.load(Ordering::SeqCst), 1, "open circuit must not call upstream");
    assert_eq!(good.calls.load(Ordering::SeqCst), 1, "healthy adapter must still run");

    let bad_key = adapter_health_key("source", CrawlSource::SearchGroup.code());
    let bad_health = storage.get_adapter_health(&bad_key).await.unwrap().expect("bad row");
    assert_eq!(bad_health.state, AdapterHealthState::Open);
    assert_eq!(bad_health.consecutive_failures, 1);
    assert!(bad_health.last_error.contains("upstream down"));

    let good_key = adapter_health_key("source", CrawlSource::ThirdPartyBot.code());
    let good_health = storage.get_adapter_health(&good_key).await.unwrap().expect("good row");
    assert_eq!(good_health.state, AdapterHealthState::Healthy);
    assert_eq!(good_health.total_successes, 1);

    // 人工恢复后，下一次调用重新获准；适配器恢复健康则正常产出。
    bad.healthy.store(true, Ordering::SeqCst);
    storage.reset_adapter_health(&bad_key, "admin-console").await.unwrap();
    let request = DiscoveryRequest::keyword("manual").with_provider("search_group_a");
    let links = registry.discover_one(&CrawlSource::SearchGroup, &request).await.unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(bad.calls.load(Ordering::SeqCst), 2);
    let recovered = storage.get_adapter_health(&bad_key).await.unwrap().unwrap();
    assert_eq!(recovered.state, AdapterHealthState::Healthy);
    assert_eq!(recovered.total_successes, 1);
    assert_eq!(recovered.total_failures, 1);
}
