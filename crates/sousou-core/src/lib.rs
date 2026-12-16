pub mod discover;
pub mod hot;
pub mod config;
pub mod error;
pub mod heartbeat;
pub mod models;
pub mod traits;

pub use config::{federation_enabled, AppConfig, BotEndpointConfig, EmbeddingMode, RankingWeights, SharedWeights};
pub use error::{Result, SousouError};
pub use models::*;
pub use traits::*;

/// reqwest is built with `rustls-no-provider`: any binary or test process that builds an
/// HTTP client must install a crypto provider first. Idempotent; safe to call anywhere.
pub fn ensure_tls_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}
