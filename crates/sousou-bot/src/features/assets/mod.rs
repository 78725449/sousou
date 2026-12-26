//! Asset-list domain: group/channel assets owned by the user.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}


pub fn variable_defs() -> Vec<sousou_core::action::VariableDef> {
    use std::collections::BTreeMap;
    use sousou_core::action::*;
    use sousou_core::ids::ActionId;
    let template = |title: &str| VariableTemplate {
        key: "asset_list".into(), title: title.into(),
        layout: VariableTemplateLayout { columns: Some(1), max_items: Some(10), max_rows: Some(10) },
        label_field: Some("title".into()),
        target: VariableTemplateTarget::Action {
            action_id: ActionId::new(actions::ASSET_OPEN_ID),
            input_bindings: BTreeMap::from([("chat_id".into(), VariableInputBinding::ItemField { key: "chat_id".into() })]),
        },
    };
    let add_template = |title: &str| VariableTemplate {
        key: "asset_add_link".into(), title: title.into(),
        layout: VariableTemplateLayout { columns: Some(1), max_items: Some(1), max_rows: Some(1) },
        label_field: None,
        target: VariableTemplateTarget::Url { url: VariableInputBinding::ItemField { key: "url".into() } },
    };
    vec![
        VariableDef {
            key: "群组资产列表".into(), title: "群组资产列表".into(), description: String::new(),
            producer_action: ActionId::new(actions::GROUP_LIST_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![
                VariableField { key: "chat_id".into(), title: "群 ID".into(), kind: ValueKind::Number },
                VariableField { key: "title".into(), title: "名称".into(), kind: ValueKind::Text },
                VariableField { key: "url".into(), title: "链接".into(), kind: ValueKind::Text },
            ],
            templates: vec![template("群组资产"), add_template("添加新群组")],
        },
        VariableDef {
            key: "频道资产列表".into(), title: "频道资产列表".into(), description: String::new(),
            producer_action: ActionId::new(actions::CHANNEL_LIST_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![
                VariableField { key: "chat_id".into(), title: "频道 ID".into(), kind: ValueKind::Number },
                VariableField { key: "title".into(), title: "名称".into(), kind: ValueKind::Text },
                VariableField { key: "url".into(), title: "链接".into(), kind: ValueKind::Text },
            ],
            templates: vec![template("频道资产"), add_template("添加新频道")],
        },
    ]
}
