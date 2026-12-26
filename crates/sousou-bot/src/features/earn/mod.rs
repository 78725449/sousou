//! Earn domain: invitation/share links, official channel link and promotion claims.

pub mod actions;
pub mod variables;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}

pub fn variable_defs() -> Vec<sousou_core::action::VariableDef> {
    variables::definitions()
}
