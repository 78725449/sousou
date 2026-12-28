//! 广告域的三个存储端口子 trait：`slots`（广告位/活动/曝光）/ `orders`（订单状态机）/ `fulfill`（投放与分成）。
//!
//! 域 = trait 粒度（§3.3）：三个文件同属广告域，故收进 `ads/`；父目录已给 `ads` 上下文，
//! 文件名不再带 `ads_` 前缀（§5.4）。

mod fulfill;
mod orders;
mod slots;

pub use fulfill::AdsFulfillStore;
pub use orders::AdsOrdersStore;
pub use slots::AdsSlotsStore;
