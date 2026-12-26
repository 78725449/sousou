//! Discover domain: category/keyword projections, recommendations and random refresh.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}


pub fn variable_defs() -> Vec<sousou_core::action::VariableDef> {
    use std::collections::BTreeMap;
    use sousou_core::action::*;
    use sousou_core::ids::ActionId;
    vec![
        VariableDef {
            key: "分类".into(), title: "分类列表".into(), description: String::new(),
            producer_action: ActionId::new(actions::CATEGORIES_QUERY_ID),
            producer_inputs: BTreeMap::from([("page".into(), serde_json::Value::from(0_i64))]),
            pagination: true,
            fields: vec![
                VariableField { key: "category_id".into(), title: "分类 ID".into(), kind: ValueKind::Text },
                VariableField { key: "title".into(), title: "分类名".into(), kind: ValueKind::Text },
            ],
            templates: vec![VariableTemplate {
                key: "category_list".into(), title: "分类列表".into(),
                layout: VariableTemplateLayout { columns: Some(3), max_items: Some(27), max_rows: Some(9) },
                label_field: Some("title".into()),
                target: VariableTemplateTarget::Action {
                    action_id: ActionId::new(actions::CATEGORY_KEYWORDS_OPEN_ID),
                    input_bindings: BTreeMap::from([("category_id".into(), VariableInputBinding::ItemField { key: "category_id".into() })]),
                },
            }],
        },
        VariableDef {
            key: "推荐位".into(), title: "推荐位".into(), description: String::new(),
            producer_action: ActionId::new(actions::RECOMMENDATIONS_QUERY_ID),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![VariableField { key: "title".into(), title: "标题".into(), kind: ValueKind::Text }],
            templates: vec![VariableTemplate {
                key: "random_button".into(), title: "随机按钮".into(),
                layout: VariableTemplateLayout { columns: Some(1), max_items: Some(1), max_rows: Some(1) },
                label_field: None,
                target: VariableTemplateTarget::Action { action_id: ActionId::new(actions::RANDOM_REFRESH_ID), input_bindings: BTreeMap::new() },
            }],
        },
    ]
}
