//! Wallet domain: recharge order creation and earnings withdrawal.

pub mod actions;
pub mod input;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}

