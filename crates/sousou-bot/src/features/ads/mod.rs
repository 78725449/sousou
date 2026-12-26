//! Ads domain: slot/order/keyword actions. Order creation and creative-edit
//! multi-step flows are migrated in the next ads slice.

pub mod actions;
pub mod variables;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}

pub fn variable_defs() -> Vec<sousou_core::action::VariableDef> {
    variables::definitions()
}
