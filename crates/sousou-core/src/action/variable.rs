//! Dynamic variables are projections of action output; templates describe the
//! data-driven button group produced from an inserted variable.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::action::{ContractViolation, ValueKind, valid_field_key};
use crate::ids::{ActionId, is_valid_action_id};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableField {
    pub key: String,
    pub title: String,
    pub kind: ValueKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableTemplateLayout {
    #[serde(default)]
    pub columns: Option<u8>,
    #[serde(default)]
    pub max_items: Option<u32>,
    #[serde(default)]
    pub max_rows: Option<u8>,
}

/// Binding from a template input to current item / page context / literal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum VariableInputBinding {
    ItemField { key: String },
    Literal { value: Value },
}

/// Each item button produced by a variable template has one target. A target
/// may invoke an atomic action (the normal case), open a URL supplied by data,
/// or point to a page id supplied by data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VariableTemplateTarget {
    Action {
        action_id: ActionId,
        #[serde(default)]
        input_bindings: BTreeMap<String, VariableInputBinding>,
    },
    Url {
        url: VariableInputBinding,
    },
    Page {
        page_id: VariableInputBinding,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariableTemplate {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub layout: VariableTemplateLayout,
    /// Field in `VariableDef.fields` used as each generated item button label.
    /// Single-item templates may omit it and use `title` as a static label.
    #[serde(default)]
    pub label_field: Option<String>,
    pub target: VariableTemplateTarget,
}

/// A dynamic variable = projection fields + one or more button templates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VariableDef {
    pub key: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub producer_action: ActionId,
    /// Literal inputs passed to `producer_action` when this variable is rendered.
    /// Parameterized query actions stay single actions; view declarations pin
    /// their inputs here instead of duplicating fixed wrapper actions.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub producer_inputs: BTreeMap<String, Value>,
    /// Whether the runtime result region may render a next-page control when
    /// the producer returns `Data.next_inputs`.
    #[serde(default)]
    pub pagination: bool,
    #[serde(default)]
    pub fields: Vec<VariableField>,
    #[serde(default)]
    pub templates: Vec<VariableTemplate>,
}

impl VariableDef {
    pub fn validate(&self) -> Vec<ContractViolation> {
        let mut out = Vec::new();
        let base = format!("variables[{}]", self.key);
        if self.key.trim().is_empty() || self.key.chars().count() > 64 {
            out.push(ContractViolation::new(
                "invalid_variable_key",
                format!("{base}.key"),
                "variable key must be 1..=64 chars",
            ));
        }
        if self.title.trim().is_empty() {
            out.push(ContractViolation::new(
                "missing_variable_title",
                format!("{base}.title"),
                "variable title cannot be empty",
            ));
        }
        if !is_valid_action_id(self.producer_action.as_str()) {
            out.push(ContractViolation::new(
                "invalid_variable_producer_action",
                format!("{base}.producer_action"),
                format!("invalid producer action `{}`", self.producer_action),
            ));
        }

        let mut seen_fields = std::collections::BTreeSet::new();
        for (idx, field) in self.fields.iter().enumerate() {
            let path = format!("{base}.fields[{idx}]");
            if !valid_field_key(&field.key) {
                out.push(ContractViolation::new(
                    "invalid_variable_field_key",
                    format!("{path}.key"),
                    format!("invalid variable field key `{}`", field.key),
                ));
            }
            if !seen_fields.insert(field.key.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_variable_field_key",
                    format!("{path}.key"),
                    format!("duplicate variable field key `{}`", field.key),
                ));
            }
            if field.title.trim().is_empty() {
                out.push(ContractViolation::new(
                    "missing_variable_field_title",
                    format!("{path}.title"),
                    "variable field title cannot be empty",
                ));
            }
            field.kind.validate(&format!("{path}.kind"), &mut out);
        }
        let mut seen_templates = std::collections::BTreeSet::new();
        for (idx, template) in self.templates.iter().enumerate() {
            let path = format!("{base}.templates[{idx}]");
            if template.key.trim().is_empty() || template.key.chars().count() > 64 {
                out.push(ContractViolation::new(
                    "invalid_template_key",
                    format!("{path}.key"),
                    "template key must be 1..=64 chars",
                ));
            }
            if !seen_templates.insert(template.key.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_template_key",
                    format!("{path}.key"),
                    format!("duplicate template key `{}`", template.key),
                ));
            }
            if template.title.trim().is_empty() {
                out.push(ContractViolation::new(
                    "missing_template_title",
                    format!("{path}.title"),
                    "template title cannot be empty",
                ));
            }
            if template.layout.columns == Some(0)
                || template.layout.max_items == Some(0)
                || template.layout.max_rows == Some(0)
            {
                out.push(ContractViolation::new(
                    "invalid_template_layout",
                    format!("{path}.layout"),
                    "template layout numbers must be > 0 when present",
                ));
            }
            match &template.label_field {
                Some(label_field) => {
                    if label_field.trim().is_empty() || !seen_fields.contains(label_field.as_str()) {
                        out.push(ContractViolation::new(
                            "template_label_field_unknown",
                            format!("{path}.label_field"),
                            format!(
                                "template label field `{label_field}` is not a declared variable field"
                            ),
                        ));
                    }
                }
                None if template.layout.max_items != Some(1) => {
                    out.push(ContractViolation::new(
                        "missing_template_label_field",
                        format!("{path}.label_field"),
                        "multi-item template must declare the field used as item label",
                    ));
                }
                None => {}
            }
            match &template.target {
                VariableTemplateTarget::Action {
                    action_id,
                    input_bindings,
                } => {
                    if !is_valid_action_id(action_id.as_str()) {
                        out.push(ContractViolation::new(
                            "invalid_template_action",
                            format!("{path}.target.action_id"),
                            format!("invalid template action `{action_id}`"),
                        ));
                    }
                    for (input, binding) in input_bindings {
                        if input.trim().is_empty() {
                            out.push(ContractViolation::new(
                                "empty_template_binding_input",
                                format!("{path}.target.input_bindings"),
                                "input binding key cannot be empty",
                            ));
                        }
                        validate_binding(
                            binding,
                            &format!("{path}.target.input_bindings[{input}]"),
                            &mut out,
                        );
                    }
                }
                VariableTemplateTarget::Url { url } => {
                    validate_binding(url, &format!("{path}.target.url"), &mut out);
                }
                VariableTemplateTarget::Page { page_id } => {
                    validate_binding(page_id, &format!("{path}.target.page_id"), &mut out);
                }
            }
        }
        out
    }
}

fn validate_binding(binding: &VariableInputBinding, path: &str, out: &mut Vec<ContractViolation>) {
    match binding {
        VariableInputBinding::ItemField { key } => {
            if key.trim().is_empty() {
                out.push(ContractViolation::new(
                    "empty_binding_key",
                    path,
                    "binding key cannot be empty",
                ));
            }
        }
        VariableInputBinding::Literal { value } => {
            if value.is_null() {
                out.push(ContractViolation::new(
                    "null_literal_binding",
                    path,
                    "literal binding cannot be null",
                ));
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variable_contract_roundtrip_and_validates() {
        let def = VariableDef {
            key: "热搜词列表".into(),
            title: "热搜词列表".into(),
            description: "来自热搜查询".into(),
            producer_action: ActionId::new("hot.keywords.query"),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![VariableField {
                key: "keyword".into(),
                title: "关键词".into(),
                kind: ValueKind::Text,
            }],
            templates: vec![VariableTemplate {
                key: "keyword_list".into(),
                title: "关键词列表".into(),
                layout: VariableTemplateLayout {
                    columns: Some(4),
                    max_items: Some(40),
                    max_rows: Some(10),
                },
                label_field: Some("keyword".into()),
                target: VariableTemplateTarget::Action {
                    action_id: ActionId::new("search.query"),
                    input_bindings: BTreeMap::from([(
                        "keyword".into(),
                        VariableInputBinding::ItemField {
                            key: "keyword".into(),
                        },
                    )]),
                },
            }],
        };
        assert!(def.validate().is_empty(), "{:?}", def.validate());
        let raw = serde_json::to_string(&def).unwrap();
        assert_eq!(serde_json::from_str::<VariableDef>(&raw).unwrap(), def);
    }

    #[test]
    fn variable_contract_rejects_bad_layout_and_duplicate_templates() {
        let def = VariableDef {
            key: "x".into(),
            title: "x".into(),
            description: String::new(),
            producer_action: ActionId::new("hot.keywords.query"),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![],
            templates: vec![
                VariableTemplate {
                    key: "t".into(),
                    title: "t".into(),
                    layout: VariableTemplateLayout {
                        columns: Some(0),
                        max_items: Some(0),
                        max_rows: Some(0),
                    },
                    label_field: Some("x".into()),
                    target: VariableTemplateTarget::Url {
                        url: VariableInputBinding::Literal {
                            value: serde_json::json!("x"),
                        },
                    },
                },
                VariableTemplate {
                    key: "t".into(),
                    title: "t2".into(),
                    layout: VariableTemplateLayout::default(),
                    label_field: None,
                    target: VariableTemplateTarget::Url {
                        url: VariableInputBinding::Literal {
                            value: serde_json::json!("y"),
                        },
                    },
                },
            ],
        };
        let codes: Vec<_> = def.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"invalid_template_layout".to_string()));
        assert!(codes.contains(&"duplicate_template_key".to_string()));
    }

    #[test]
    fn variable_template_requires_known_label_for_multi_item_groups() {
        let mut def = VariableDef {
            key: "热搜词列表".into(),
            title: "热搜词列表".into(),
            description: String::new(),
            producer_action: ActionId::new("hot.keywords.query"),
            producer_inputs: BTreeMap::new(),
            pagination: false,
            fields: vec![VariableField {
                key: "keyword".into(),
                title: "关键词".into(),
                kind: ValueKind::Text,
            }],
            templates: vec![VariableTemplate {
                key: "keyword_list".into(),
                title: "关键词列表".into(),
                layout: VariableTemplateLayout {
                    columns: Some(4),
                    max_items: Some(40),
                    max_rows: Some(10),
                },
                label_field: None,
                target: VariableTemplateTarget::Action {
                    action_id: ActionId::new("search.query"),
                    input_bindings: BTreeMap::from([(
                        "keyword".into(),
                        VariableInputBinding::ItemField { key: "keyword".into() },
                    )]),
                },
            }],
        };
        let codes: Vec<_> = def.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"missing_template_label_field".to_string()));

        def.templates[0].label_field = Some("missing".into());
        let codes: Vec<_> = def.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"template_label_field_unknown".to_string()));

        def.templates[0].label_field = Some("keyword".into());
        assert!(def.validate().is_empty(), "{:?}", def.validate());
    }
}
