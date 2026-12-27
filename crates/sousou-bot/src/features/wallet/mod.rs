//! Wallet domain: recharge order creation and earnings withdrawal.

pub mod actions;
pub mod input;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}


use std::collections::BTreeMap;

use sousou_core::ids::ActionId;
use sousou_core::action::{
    VariableDef, VariableField, VariableInputBinding, VariableTemplate,
    VariableTemplateLayout, VariableTemplateTarget, ValueKind,
};

/// Dynamic variable projection declared by the wallet feature. The variable is
/// data from `wallet.recharge.options`; its template binds each item amount
/// into `wallet.recharge.create_order`.
pub fn variables() -> Vec<VariableDef> {
    vec![VariableDef {
        key: "充值金额".into(),
        title: "充值金额".into(),
        description: String::new(),
        producer_action: ActionId::new(actions::RECHARGE_OPTIONS_ID),
            producer_inputs: BTreeMap::new(),
        pagination: false,
        fields: vec![
            VariableField {
                key: "amount_cents".into(),
                title: "金额（分）".into(),
                kind: ValueKind::Number,
            },
            VariableField {
                key: "label".into(),
                title: "文案".into(),
                kind: ValueKind::Text,
            },
        ],
        templates: vec![VariableTemplate {
            key: "recharge_amounts".into(),
            title: "充值金额".into(),
            layout: VariableTemplateLayout {
                columns: Some(1),
                max_items: Some(8),
                max_rows: Some(8),
            },
            label_field: Some("label".into()),
            target: VariableTemplateTarget::Action {
                action_id: ActionId::new(actions::RECHARGE_CREATE_ORDER_ID),
                input_bindings: BTreeMap::from([(
                    "amount".into(),
                    VariableInputBinding::ItemField {
                        key: "amount_cents".into(),
                    },
                )]),
            },
        }],
    }]
}

