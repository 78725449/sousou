//! Search domain: keyword search action and shared page rendering.

pub mod actions;
pub mod service;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}
