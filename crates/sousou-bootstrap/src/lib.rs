//! Process-level bootstrap helpers that are *not* domain logic.
//!
//! `sousou-core` is meant to stay a pure domain crate, so anything that touches
//! process-global runtime state (TLS crypto provider registration, …) lives here
//! instead. Every binary / test process that builds an HTTP client can depend on
//! this crate without pulling in the rest of the workspace.

/// reqwest is built with `rustls-no-provider`: any binary or test process that builds an
/// HTTP client must install a crypto provider first. Idempotent; safe to call anywhere.
pub fn ensure_tls_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}
