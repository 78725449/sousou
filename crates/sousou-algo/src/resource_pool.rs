//! B05: independent resource pools for external calls (query embedding, remote leaves).
//! They bound only the named resource; they are never a global search concurrency gate.
use sousou_core::ResourcePoolMetrics;
use std::future::Future;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

pub struct ResourcePool {
    limit: usize,
    semaphore: tokio::sync::Semaphore,
    in_flight: AtomicUsize,
    waiting: AtomicUsize,
    acquired_total: AtomicU64,
    waits_total: AtomicU64,
    max_wait_ms: AtomicU64,
}

impl ResourcePool {
    pub fn new(limit: usize) -> Self {
        let limit = limit.max(1);
        Self {
            limit,
            semaphore: tokio::sync::Semaphore::new(limit),
            in_flight: AtomicUsize::new(0),
            waiting: AtomicUsize::new(0),
            acquired_total: AtomicU64::new(0),
            waits_total: AtomicU64::new(0),
            max_wait_ms: AtomicU64::new(0),
        }
    }

    pub fn from_env(var: &str, default: usize) -> Self {
        let limit = std::env::var(var)
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(default);
        Self::new(limit)
    }

    pub async fn run<F, T>(&self, future: F) -> T
    where
        F: Future<Output = T>,
    {
        let started = Instant::now();
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let waiting_guard = WaitingGuard(&self.waiting);
        let permit = self.semaphore.acquire().await.ok();
        drop(waiting_guard);
        let waited_ms = started.elapsed().as_millis() as u64;
        if waited_ms > 0 {
            self.waits_total.fetch_add(1, Ordering::Relaxed);
            self.max_wait_ms.fetch_max(waited_ms, Ordering::Relaxed);
        }
        self.acquired_total.fetch_add(1, Ordering::Relaxed);
        self.in_flight.fetch_add(1, Ordering::Relaxed);
        let _guard = InFlightGuard(&self.in_flight);
        let out = future.await;
        drop(permit);
        out
    }

    pub fn snapshot(&self) -> ResourcePoolMetrics {
        ResourcePoolMetrics {
            limit: self.limit,
            available: self.semaphore.available_permits(),
            in_flight: self.in_flight.load(Ordering::Relaxed),
            waiting: self.waiting.load(Ordering::Relaxed),
            acquired_total: self.acquired_total.load(Ordering::Relaxed),
            waits_total: self.waits_total.load(Ordering::Relaxed),
            max_wait_ms: self.max_wait_ms.load(Ordering::Relaxed),
        }
    }
}

struct InFlightGuard<'a>(&'a AtomicUsize);

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

struct WaitingGuard<'a>(&'a AtomicUsize);

impl Drop for WaitingGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn pool_limits_only_its_own_calls_and_reports_waiters() {
        let pool = Arc::new(ResourcePool::new(1));
        let first = {
            let pool = pool.clone();
            tokio::spawn(async move {
                pool.run(async {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    1
                })
                .await
            })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        let second = {
            let pool = pool.clone();
            tokio::spawn(async move { pool.run(async { 2 }).await })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        let during = pool.snapshot();
        assert_eq!(during.limit, 1);
        assert_eq!(during.in_flight, 1);
        assert!(during.waiting >= 1 || during.waits_total >= 1);

        assert_eq!(first.await.unwrap(), 1);
        assert_eq!(second.await.unwrap(), 2);
        let after = pool.snapshot();
        assert_eq!(after.in_flight, 0);
        assert_eq!(after.available, 1);
        assert_eq!(after.acquired_total, 2);
        assert!(after.waits_total >= 1);
    }
}
