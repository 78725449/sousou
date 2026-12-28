//! 广告域（MemoryStorage）：`slots` / `orders` / `fulfill` 三个域 trait 的内存实现。
//!
//! 与 `core/traits/storage/ads/` 及 `pg/ads/` 同名同构（§3.3）。

mod fulfill;
mod orders;
mod slots;
