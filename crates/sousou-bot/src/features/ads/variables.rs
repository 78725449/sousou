use std::collections::BTreeMap;

use sousou_core::action::{
    ValueKind, VariableDef, VariableField, VariableInputBinding, VariableTemplate,
    VariableTemplateLayout, VariableTemplateTarget,
};
use sousou_core::ids::ActionId;

pub fn definitions() -> Vec<VariableDef> {
    vec![
        VariableDef {
            key: "广告位".into(),
            title: "广告位".into(),
            description: String::new(),
            producer_action: ActionId::new(super::actions::SLOTS_QUERY_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![
                VariableField { key: "slot_id".into(), title: "广告位 ID".into(), kind: ValueKind::Number },
                VariableField { key: "title".into(), title: "广告位".into(), kind: ValueKind::Text },
            ],
            templates: vec![VariableTemplate {
                key: "ad_slot_list".into(),
                title: "广告位列表".into(),
                layout: VariableTemplateLayout { columns: Some(1), max_items: Some(20), max_rows: Some(20) },
                label_field: Some("title".into()),
                target: VariableTemplateTarget::Action {
                    action_id: ActionId::new(super::actions::ORDER_CREATE_ID),
                    input_bindings: BTreeMap::from([(
                        "slot_id".into(),
                        VariableInputBinding::ItemField { key: "slot_id".into() },
                    )]),
                },
            }],
        },
        VariableDef {
            key: "广告关键词".into(),
            title: "广告关键词".into(),
            description: String::new(),
            producer_action: ActionId::new(super::actions::KEYWORD_HOT_QUERY_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![
                VariableField { key: "keyword".into(), title: "关键词".into(), kind: ValueKind::Text },
            ],
            templates: vec![VariableTemplate {
                key: "ad_keyword_list".into(),
                title: "热门关键词".into(),
                layout: VariableTemplateLayout { columns: Some(2), max_items: Some(10), max_rows: Some(5) },
                label_field: Some("keyword".into()),
                target: VariableTemplateTarget::Action {
                    action_id: ActionId::new(super::actions::KEYWORD_VIEW_ID),
                    input_bindings: BTreeMap::from([(
                        "keyword".into(),
                        VariableInputBinding::ItemField { key: "keyword".into() },
                    )]),
                },
            }],
        },
        VariableDef {
            key: "到期关键词".into(),
            title: "到期关键词".into(),
            description: String::new(),
            producer_action: ActionId::new(super::actions::KEYWORD_EXPIRING_QUERY_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![
                VariableField { key: "keyword".into(), title: "关键词".into(), kind: ValueKind::Text },
                VariableField { key: "rank".into(), title: "名次".into(), kind: ValueKind::Number },
            ],
            templates: vec![VariableTemplate {
                key: "ad_expiring_list".into(),
                title: "到期关键词".into(),
                layout: VariableTemplateLayout { columns: Some(2), max_items: Some(6), max_rows: Some(3) },
                label_field: Some("keyword".into()),
                target: VariableTemplateTarget::Action {
                    action_id: ActionId::new(super::actions::KEYWORD_VIEW_ID),
                    input_bindings: BTreeMap::from([(
                        "keyword".into(),
                        VariableInputBinding::ItemField { key: "keyword".into() },
                    )]),
                },
            }],
        },
    ]
}
