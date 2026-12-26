//! Ranking domain: one atomic entries query and four board projections.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}

const BOARDS: &[(&str, &str, &str)] = &[
    ("榜单条目", "新秀榜条目", "newcomer"),
    ("频道榜条目", "频道榜条目", "channel"),
    ("群组榜条目", "群组榜条目", "group"),
    ("内容榜条目", "内容榜条目", "video"),
];

pub fn variable_defs() -> Vec<sousou_core::action::VariableDef> {
    use std::collections::BTreeMap;
    use serde_json::Value;
    use sousou_core::action::*;
    use sousou_core::ids::ActionId;
    BOARDS.iter().map(|(key, title, board)| VariableDef {
        key: (*key).into(),
        title: (*title).into(),
        description: String::new(),
        producer_action: ActionId::new(actions::ENTRIES_QUERY_ID),
        producer_inputs: BTreeMap::from([
            ("board".to_string(), Value::from(*board)),
            ("sub".to_string(), Value::from("all")),
            ("sort".to_string(), Value::from("rel")),
            ("minor".to_string(), Value::from(false)),
            ("page".to_string(), Value::from(1)),
        ]),
        pagination: true,
        fields: vec![VariableField { key: "title".into(), title: "榜单".into(), kind: ValueKind::Text }],
        templates: vec![],
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking_variables_pin_one_query_per_board() {
        let vars = variable_defs();
        assert_eq!(vars.len(), 4);
        assert!(vars.iter().all(|v| v.producer_action.as_str() == "ranking.entries.query"));
        assert_eq!(vars[3].producer_inputs.get("board").and_then(|v| v.as_str()), Some("video"));
    }
}
