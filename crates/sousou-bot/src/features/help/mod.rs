//! Help domain: fixed tutorial search actions.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}
