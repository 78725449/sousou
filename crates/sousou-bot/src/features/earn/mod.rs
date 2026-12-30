//! Earn domain: invitation/share links, official channel link and promotion claims.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}

