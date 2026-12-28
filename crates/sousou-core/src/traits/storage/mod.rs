//! `StorageRepository` 的域子 trait（按域拆分，2026-12-27）。
//!
//! 每个文件一个域 trait；组合 trait 与 blanket impl 在 `traits.rs`。

mod admission;
mod ads_fulfill;
mod ads_orders;
mod ads_slots;
mod annotations;
mod bots;
mod catalog;
mod crawl;
mod earning;
mod hot;
mod menu;
mod moderation;
mod ops;
mod payments;
mod peers;
mod safety;
mod settings;
mod tasks;
mod traffic;
mod users;
mod wallet;

pub use admission::AdmissionStore;
pub use ads_fulfill::AdsFulfillStore;
pub use ads_orders::AdsOrdersStore;
pub use ads_slots::AdsSlotsStore;
pub use annotations::{AnnotationsStore, SearchLogRecordExt};
pub use bots::BotsStore;
pub use catalog::CatalogStore;
pub use crawl::CrawlStore;
pub use earning::EarningStore;
pub use hot::HotStore;
pub use menu::MenuStore;
pub use moderation::ModerationStore;
pub use ops::OpsStore;
pub use payments::{PaymentOrderCreation, PaymentsStore};
pub use peers::PeersStore;
pub use safety::SafetyStore;
pub use settings::SettingsStore;
pub use tasks::TasksStore;
pub use traffic::TrafficStore;
pub use users::UsersStore;
pub use wallet::WalletStore;
