pub mod discover;
pub mod discovery;
pub mod adapter_health;
pub mod ads;
pub mod earning;
pub mod hot;
pub mod keyword;
pub mod keyword_rank;
pub mod action;
pub mod ids;

pub use ids::{ActionId, ButtonId, PageId};
pub mod menu;
pub mod collector;
pub mod config;
pub mod peer_identity;
pub mod content_boards;
pub mod error;
pub mod heartbeat;
pub mod index_contract;
pub mod index_stats;
pub mod incremental_sync;
pub mod models;
pub mod node_roles;
pub mod notify;
pub mod notify_templates;
pub mod digest;
pub mod token_crypto;
pub mod brand;
pub mod body_vars;
pub mod bot_profile;
pub mod traits;
pub mod resilience;
pub mod product_pipeline;
pub mod queries;
pub mod search_cursor;
pub mod search_links;
pub mod side_effect;
pub mod source;
pub mod traffic;
pub mod trend;
pub mod annotation;
pub mod user;
pub mod view;

pub use collector::*;
pub use peer_identity::*;
pub use config::{AppConfig, BotEndpointConfig, EmbeddingMode, RankingWeights, RemoteLeafPeer, SharedWeights, parse_remote_leaf_peers};
pub use error::{Result, SousouError};
pub use index_contract::*;
pub use index_stats::*;
pub use incremental_sync::*;
pub use adapter_health::*;
pub use ads::*;
pub use annotation::*;
pub use content_boards::*;
pub use digest::*;
pub use discovery::*;
pub use keyword::*;
pub use keyword_rank::*;
pub use menu::*;
pub use earning::*;
pub use models::*;
pub use node_roles::*;
pub use traits::*;
pub use resilience::*;
pub use product_pipeline::*;
pub use queries::*;
pub use search_cursor::*;
pub use search_links::{SearchTrackedLinks, build_search_tracked_links};
pub use side_effect::*;
pub use source::*;
pub use traffic::*;
pub use trend::*;
pub use user::*;

/// reqwest is built with `rustls-no-provider`: any binary or test process that builds an
/// HTTP client must install a crypto provider first. Idempotent; safe to call anywhere.
pub fn ensure_tls_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

