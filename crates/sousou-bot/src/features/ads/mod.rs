//! Ads domain: slot/order/keyword actions. Order creation and creative-edit
//! multi-step flows are migrated in the next ads slice.

pub mod actions;
pub mod ads_keywords;
pub mod ads_orders;
pub mod ads_slots;
pub mod draft;
pub mod variables;

use sousou_core::action::{ActionInputField, InputSource, ValueKind};

pub const SLOTS_QUERY_ID: &str = "ads.slots.query";
pub const ORDER_CREATE_ID: &str = "ads.order.create";
pub const ORDER_EDIT_ID: &str = "ads.order.edit_creative";
pub const ORDER_VIEW_ID: &str = "ads.order.view";
pub const ORDER_PAY_ID: &str = "ads.order.pay";
pub const ORDER_RECHARGE_ID: &str = "ads.order.recharge";
pub const KEYWORD_HOT_QUERY_ID: &str = "ads.keyword.hot.query";
pub const KEYWORD_EXPIRING_QUERY_ID: &str = "ads.keyword.expiring.query";
pub const KEYWORD_VIEW_ID: &str = "ads.keyword.view";
pub const KEYWORD_QUOTE_ID: &str = "ads.keyword.quote";
pub const KEYWORD_BUY_ID: &str = "ads.keyword.buy";
pub const KEYWORD_REMINDER_SET_ID: &str = "ads.keyword.reminder.set";

pub(super) fn number_input(key: &str, label: &str, required: bool, sources: &[InputSource]) -> ActionInputField {
    ActionInputField {
        key: key.into(), label: label.into(), kind: ValueKind::Number, required,
        allowed_sources: sources.to_vec(),
    }
}

pub(super) fn text_input(key: &str, label: &str, required: bool, sources: &[InputSource]) -> ActionInputField {
    ActionInputField {
        key: key.into(), label: label.into(), kind: ValueKind::Text, required,
        allowed_sources: sources.to_vec(),
    }
}

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}

pub fn variable_defs() -> Vec<sousou_core::action::VariableDef> {
    variables::definitions()
}
