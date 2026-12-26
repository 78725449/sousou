//! Clone-bot guidance action. The token-forwarding event handler stays in the
//! clone integration layer; this module only owns the user-facing atomic read action.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}
