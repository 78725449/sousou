//! 广告域（PostgresRedisStorage）：`slots` / `orders` / `fulfill` 三个域 trait 的 PG 实现。
//!
//! 与 `core/traits/storage/ads/` 及 `memory/ads/` 同名同构（§3.3）。

mod fulfill;
mod orders;
mod slots;
