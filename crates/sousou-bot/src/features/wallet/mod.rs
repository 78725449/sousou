//! Wallet domain: recharge order creation and earnings withdrawal.

pub mod actions;
pub mod input;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}


use std::collections::BTreeMap;

use sousou_core::action::{
    EntryTarget, EntrypointSpec, VariableDef, VariableField, VariableInputBinding, VariableTemplate,
    VariableTemplateLayout, VariableTemplateTarget, CommandKind, EntryScope, ValueKind,
};
use sousou_core::ids::{ActionId, PageId};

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

/// Command entry declarations owned by the wallet feature. Runtime command
/// dispatch is migrated in a later slice; this is the catalog projection.
pub fn entrypoints() -> Vec<EntrypointSpec> {
    vec![EntrypointSpec {
        command: "recharge".into(),
        title: "💳 充值".into(),
        scope: EntryScope::Bot,
        kind: CommandKind::Menu,
        admin_only: false,
        published: true,
        order: 90,
        aliases: Vec::new(),
        target: EntryTarget::Page {
            page_id: PageId::new("cmd:bot:recharge"),
        },
    }]
}
