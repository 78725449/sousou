//! Discover domain: category/keyword projections, recommendations and random refresh.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}


