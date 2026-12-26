//! 双后端（memory + PostgreSQL/Redis）后端工厂，供 `storage_contract` 各子模块复用。
//!
//! 语义与各子模块里原有的 `backends()` 完全一致：
//!   * `MemoryStorage` 始终返回，永远跑；
//!   * `TEST_DATABASE_URL` 与 `TEST_REDIS_URL` **都**设置时才追加 PostgreSQL 后端；
//!   * 任一未设置 → 只打印一行 eprintln 说明并跳过 PG 后端（**不 panic**、不 `#[ignore]`）。
//!
//! 这样「未设 env」的机器（开发机、无 PG/Redis 的本机）编译通过且测试全绿，
//! 「设了 env」的机器（CI）自动跑同一套断言的两个后端。

use sousou_storage::{MemoryStorage, PostgresRedisStorage};
use std::sync::Arc;

/// 存储后端的统一句柄类型（与各 contract 子模块里的 `type Store` 相同）。
pub type Store = Arc<dyn sousou_core::StorageRepository>;

/// 后端名 → 存储句柄。第一项永远是 memory，第二项（若启用）是 postgres。
pub async fn backends() -> Vec<(&'static str, Store)> {
    backends_with(false).await
}

/// 同 [`backends`]，额外支持「只要 PostgreSQL 后端」的用法（PG contract env 测试用）：
/// `only_pg = true` 时不返回 memory 后端。
///
/// env 未设置时返回空 Vec（调用方据此 skip）。
pub async fn backends_with(only_pg: bool) -> Vec<(&'static str, Store)> {
    let mut out: Vec<(&'static str, Store)> = Vec::new();
    if !only_pg {
        out.push(("memory", Arc::new(MemoryStorage::new())));
    }
    match (
        std::env::var("TEST_DATABASE_URL"),
        std::env::var("TEST_REDIS_URL"),
    ) {
        (Ok(db), Ok(redis)) => {
            let pg = PostgresRedisStorage::connect(&db, &redis)
                .await
                .expect("TEST_DATABASE_URL/TEST_REDIS_URL set but connection failed");
            out.push(("postgres", Arc::new(pg)));
        }
        _ => eprintln!("TEST_DATABASE_URL/TEST_REDIS_URL not set: skipping PostgreSQL backend"),
    }
    out
}

/// 是否已配置真实 PostgreSQL/Redis 后端（供需要「未设就整文件 skip」的测试判断）。
#[allow(dead_code)] // 公共测试设施：pg_contract_env 直读 env；其它新 contract 模块可直接用
pub fn postgres_env_present() -> bool {
    std::env::var("TEST_DATABASE_URL").is_ok() && std::env::var("TEST_REDIS_URL").is_ok()
}
