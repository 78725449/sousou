//! Hot-search domain: one atomic keyword query plus view projections.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}

const WINDOWS: &[(&str, &str, &str)] = &[
    ("热搜词列表", "今日热搜词", "today"),
    ("热搜词列表·近三天", "近三天热搜词", "3d"),
    ("热搜词列表·近七天", "近七天热搜词", "7d"),
    ("热搜词列表·近一月", "近一月热搜词", "30d"),
    ("热搜词列表·近三月", "近三月热搜词", "90d"),
];

pub fn variable_defs() -> Vec<sousou_core::action::VariableDef> {
    use std::collections::BTreeMap;
    use serde_json::Value;
    use sousou_core::action::*;
    use sousou_core::ids::ActionId;
    WINDOWS.iter().map(|(key, title, window)| VariableDef {
        key: (*key).into(),
        title: (*title).into(),
        description: String::new(),
        producer_action: ActionId::new(actions::KEYWORDS_QUERY_ID),
        producer_inputs: BTreeMap::from([("window".to_string(), Value::from(*window))]),
        pagination: false,
        fields: vec![
            VariableField { key: "keyword".into(), title: "关键词".into(), kind: ValueKind::Text },
            VariableField { key: "rank".into(), title: "名次".into(), kind: ValueKind::Number },
        ],
        templates: vec![VariableTemplate {
            key: "keyword_list".into(), title: "关键词列表".into(),
            layout: VariableTemplateLayout { columns: Some(4), max_items: Some(40), max_rows: Some(10) },
            label_field: Some("keyword".into()),
            target: VariableTemplateTarget::Action {
                action_id: ActionId::new("search.query"),
                input_bindings: BTreeMap::from([("keyword".into(), VariableInputBinding::ItemField { key: "keyword".into() })]),
            },
        }],
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_variables_pin_one_query_per_window() {
        let vars = variable_defs();
        assert_eq!(vars.len(), 5);
        assert!(vars.iter().all(|v| v.producer_action.as_str() == "hot.keywords.query"));
        assert_eq!(vars[0].producer_inputs.get("window").and_then(|v| v.as_str()), Some("today"));
        assert_eq!(vars[4].producer_inputs.get("window").and_then(|v| v.as_str()), Some("90d"));
    }
}
