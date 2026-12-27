//! `StorageRepository` 的域子 trait（按域拆分，2026-12-27）。
//!
//! 每个文件一个域 trait；组合 trait 与 blanket impl 在 `traits.rs`。

pub mod admission;
pub mod ads_fulfill;
pub mod ads_orders;
pub mod ads_slots;
pub mod annotations;
pub mod bots;
pub mod catalog;
pub mod crawl;
pub mod earning;
pub mod hot;
pub mod menu;
pub mod moderation;
pub mod ops;
pub mod payments;
pub mod peers;
pub mod safety;
pub mod settings;
pub mod tasks;
pub mod traffic;
pub mod users;
pub mod wallet;

pub use admission::AdmissionStore;
pub use ads_fulfill::AdsFulfillStore;
pub use ads_orders::AdsOrdersStore;
pub use ads_slots::AdsSlotsStore;
pub use annotations::AnnotationsStore;
pub use bots::BotsStore;
pub use catalog::CatalogStore;
pub use crawl::CrawlStore;
pub use earning::EarningStore;
pub use hot::HotStore;
pub use menu::MenuStore;
pub use moderation::ModerationStore;
pub use ops::OpsStore;
pub use payments::PaymentsStore;
pub use peers::PeersStore;
pub use safety::SafetyStore;
pub use settings::SettingsStore;
pub use tasks::TasksStore;
pub use traffic::TrafficStore;
pub use users::UsersStore;
pub use wallet::WalletStore;
