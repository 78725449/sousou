//! Frozen projection consumed by the menu editor, command router and preview.
//! Contains only data; executable handlers live in the bot runtime registry.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::action::{
    ActionDef, ActionOutputKind, ContractViolation, EntryTarget, EntrypointSpec, InputSource,
    VariableDef, VariableInputBinding, VariableTemplateTarget,
};
use crate::ids::ActionId;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OrchestrationCatalog {
    #[serde(default)]
    pub actions: Vec<ActionDef>,
    #[serde(default)]
    pub entrypoints: Vec<EntrypointSpec>,
    #[serde(default)]
    pub variables: Vec<VariableDef>,
}

impl OrchestrationCatalog {
    pub fn action(&self, id: &ActionId) -> Option<&ActionDef> {
        self.actions.iter().find(|a| &a.id == id)
    }

    pub fn variable(&self, key: &str) -> Option<&VariableDef> {
        self.variables.iter().find(|v| v.key == key)
    }

    pub fn validate(&self) -> Vec<ContractViolation> {
        let mut out = Vec::new();

        let mut action_ids = BTreeSet::new();
        for (idx, action) in self.actions.iter().enumerate() {
            out.extend(action.validate());
            if !action_ids.insert(action.id.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_action_id",
                    format!("actions[{idx}].id"),
                    format!("duplicate action id `{}`", action.id),
                ));
            }
        }
        let actions: BTreeMap<&str, &ActionDef> =
            self.actions.iter().map(|a| (a.id.as_str(), a)).collect();

        let mut entry_keys = BTreeSet::new();
        for (idx, ep) in self.entrypoints.iter().enumerate() {
            out.extend(ep.validate());
            if !entry_keys.insert(format!("{:?}:{}", ep.scope, ep.command)) {
                out.push(ContractViolation::new(
                    "duplicate_entrypoint",
                    format!("entrypoints[{idx}]"),
                    format!("duplicate entrypoint for {:?} `/{}`", ep.scope, ep.command),
                ));
            }
            for (alias_idx, alias) in ep.aliases.iter().enumerate() {
                if !entry_keys.insert(format!("{:?}:{}", ep.scope, alias)) {
                    out.push(ContractViolation::new(
                        "duplicate_entrypoint_route",
                        format!("entrypoints[{idx}].aliases[{alias_idx}]"),
                        format!("command route {:?} `/{}` is already registered", ep.scope, alias),
                    ));
                }
            }
            if let EntryTarget::Action { action_id } = &ep.target {
                if !actions.contains_key(action_id.as_str()) {
                    out.push(ContractViolation::new(
                        "entrypoint_action_missing",
                        format!("entrypoints[{idx}].target.action_id"),
                        format!("entrypoint targets unknown action `{action_id}`"),
                    ));
                }
            }
        }

        let mut variable_keys = BTreeSet::new();
        for (idx, variable) in self.variables.iter().enumerate() {
            out.extend(variable.validate());
            if !variable_keys.insert(variable.key.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_variable_key",
                    format!("variables[{idx}].key"),
                    format!("duplicate variable key `{}`", variable.key),
                ));
            }
            let Some(producer) = actions.get(variable.producer_action.as_str()) else {
                out.push(ContractViolation::new(
                    "variable_producer_missing",
                    format!("variables[{idx}].producer_action"),
                    format!(
                        "variable producer action `{}` does not exist",
                        variable.producer_action
                    ),
                ));
                continue;
            };
            if producer.output.kind != ActionOutputKind::Data {
                out.push(ContractViolation::new(
                    "variable_producer_not_data",
                    format!("variables[{idx}].producer_action"),
                    format!(
                        "variable producer action `{}` must output Data",
                        producer.id
                    ),
                ));
            }
            let producer_inputs: BTreeMap<&str, &crate::action::ActionInputField> = producer
                .input
                .fields
                .iter()
                .map(|f| (f.key.as_str(), f))
                .collect();
            for (input_key, value) in &variable.producer_inputs {
                let Some(field) = producer_inputs.get(input_key.as_str()) else {
                    out.push(ContractViolation::new(
                        "variable_producer_input_unknown",
                        format!("variables[{idx}].producer_inputs[{input_key}]"),
                        format!(
                            "producer input `{input_key}` is not declared by action `{}`",
                            producer.id
                        ),
                    ));
                    continue;
                };
                let type_ok = match &field.kind {
                    crate::action::ValueKind::Text => value.is_string(),
                    crate::action::ValueKind::Number => value.is_number() || value.is_string(),
                    crate::action::ValueKind::Bool => value.is_boolean() || value.is_string(),
                    crate::action::ValueKind::Select { options } => value
                        .as_str()
                        .is_some_and(|v| options.iter().any(|o| o.value == v)),
                };
                if !type_ok {
                    out.push(ContractViolation::new(
                        "variable_producer_input_invalid",
                        format!("variables[{idx}].producer_inputs[{input_key}]"),
                        format!(
                            "producer input `{input_key}` value does not match action `{}` schema",
                            producer.id
                        ),
                    ));
                }
            }
            for field in &producer.input.fields {
                if field.required && !variable.producer_inputs.contains_key(&field.key) {
                    out.push(ContractViolation::new(
                        "variable_producer_input_missing",
                        format!("variables[{idx}].producer_inputs[{}]", field.key),
                        format!(
                            "required producer input `{}` is not bound for action `{}`",
                            field.key, producer.id
                        ),
                    ));
                }
            }
            let producer_fields: BTreeMap<&str, &crate::action::ActionOutputField> = producer
                .output
                .fields
                .iter()
                .map(|f| (f.key.as_str(), f))
                .collect();
            let variable_fields: BTreeSet<&str> =
                variable.fields.iter().map(|f| f.key.as_str()).collect();
            for (field_idx, field) in variable.fields.iter().enumerate() {
                match producer_fields.get(field.key.as_str()) {
                    None => out.push(ContractViolation::new(
                        "variable_field_not_in_producer",
                        format!("variables[{idx}].fields[{field_idx}]"),
                        format!(
                            "variable field `{}` is not declared by producer `{}`",
                            field.key, producer.id
                        ),
                    )),
                    Some(producer_field) if producer_field.kind != field.kind => {
                        out.push(ContractViolation::new(
                            "variable_field_kind_mismatch",
                            format!("variables[{idx}].fields[{field_idx}].kind"),
                            format!(
                                "variable field `{}` kind does not match producer `{}` output kind",
                                field.key, producer.id
                            ),
                        ));
                    }
                    Some(_) => {}
                }
            }
            for (template_idx, template) in variable.templates.iter().enumerate() {
                let path = format!("variables[{idx}].templates[{template_idx}].target");
                match &template.target {
                    VariableTemplateTarget::Action {
                        action_id,
                        input_bindings,
                    } => {
                        let Some(action) = actions.get(action_id.as_str()) else {
                            out.push(ContractViolation::new(
                                "template_action_missing",
                                format!("{path}.action_id"),
                                format!("template action `{action_id}` does not exist"),
                            ));
                            continue;
                        };
                        let allowed_inputs: BTreeMap<&str, &crate::action::ActionInputField> =
                            action.input.fields.iter().map(|f| (f.key.as_str(), f)).collect();
                        for (input, binding) in input_bindings {
                            let input_path = format!("{path}.input_bindings[{input}]");
                            match allowed_inputs.get(input.as_str()) {
                                None => out.push(ContractViolation::new(
                                    "template_input_unknown",
                                    input_path.clone(),
                                    format!(
                                        "binding input `{input}` is not declared by action `{action_id}`"
                                    ),
                                )),
                                Some(action_input) => {
                                    let needed = match binding {
                                        VariableInputBinding::ItemField { .. } => {
                                            InputSource::CurrentItem
                                        }
                                        VariableInputBinding::Literal { .. } => {
                                            InputSource::Literal
                                        }
                                    };
                                    if !action_input.allowed_sources.contains(&needed) {
                                        out.push(ContractViolation::new(
                                            "template_input_source_not_allowed",
                                            input_path.clone(),
                                            format!(
                                                "action `{action_id}` input `{input}` does not allow source `{needed:?}`"
                                            ),
                                        ));
                                    }
                                }
                            }
                            validate_template_binding(
                                binding,
                                &variable_fields,
                                &input_path,
                                &mut out,
                            );
                        }
                    }
                    VariableTemplateTarget::Url { url } => {
                        validate_template_binding(
                            url,
                            &variable_fields,
                            &format!("{path}.url"),
                            &mut out,
                        );
                    }
                    VariableTemplateTarget::Page { page_id } => {
                        validate_template_binding(
                            page_id,
                            &variable_fields,
                            &format!("{path}.page_id"),
                            &mut out,
                        );
                    }
                }
            }
        }

        out
    }
}
fn validate_template_binding(
    binding: &VariableInputBinding,
    variable_fields: &BTreeSet<&str>,
    path: &str,
    out: &mut Vec<ContractViolation>,
) {
    if let VariableInputBinding::ItemField { key } = binding {
        if !variable_fields.contains(key.as_str()) {
            out.push(ContractViolation::new(
                "template_binding_unknown_item_field",
                path,
                format!("binding references unknown variable field `{key}`"),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{
        ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract, ActionOutputField,
        CommandKind, EntryScope, InputSource, ValueKind, VariableField, VariableInputBinding,
        VariableTemplate, VariableTemplateLayout, VariableTemplateTarget,
    };

    fn read_action(id: &str, field: &str) -> ActionDef {
        ActionDef {
            id: ActionId::new(id),
            title: id.into(),
            description: String::new(),
            input: ActionInputSchema::default(),
            output: ActionOutputContract {
                kind: ActionOutputKind::Data,
                fields: vec![ActionOutputField {
                    key: field.into(),
                    label: field.into(),
                    kind: ValueKind::Text,
                }],
            },
            effect: ActionEffect::Read,
            binding_mode: crate::action::ActionBindingMode::Producer,
        }
    }

    #[test]
    fn catalog_validates_cross_references() {
        let search = ActionDef {
            id: ActionId::new("search.query"),
            title: "搜索".into(),
            description: String::new(),
            input: ActionInputSchema {
                fields: vec![ActionInputField {
                    key: "keyword".into(),
                    label: "关键词".into(),
                    kind: ValueKind::Text,
                    required: true,
                    allowed_sources: vec![InputSource::CurrentItem, InputSource::UserInput],
                }],
            },
            output: ActionOutputContract::default(),
            effect: ActionEffect::Read,
            binding_mode: crate::action::ActionBindingMode::Template,
        };
        let mut catalog = OrchestrationCatalog {
            actions: vec![read_action("hot.keywords.query", "keyword"), search],
            entrypoints: vec![EntrypointSpec {
                command: "hotkeys".into(),
                title: "热搜".into(),
                scope: EntryScope::Bot,
                // 页面目标已删（§11 步骤 6），菜单命令只能指向动作 → kind 用 Utility。
                kind: CommandKind::Utility,
                admin_only: false,
                published: true,
                order: 1,
                aliases: Vec::new(),
                target: EntryTarget::Action {
                    action_id: ActionId::new("hot.keywords.query"),
                },
            }],
            variables: vec![VariableDef {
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
                    layout: VariableTemplateLayout::default(),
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
            }],
        };
        assert!(catalog.validate().is_empty(), "{:?}", catalog.validate());

        catalog.variables[0].producer_action = ActionId::new("missing.action");
        catalog.entrypoints[0].target = EntryTarget::Action {
            action_id: ActionId::new("missing.action"),
        };
        let codes: Vec<_> = catalog.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"variable_producer_missing".to_string()));
        assert!(codes.contains(&"entrypoint_action_missing".to_string()));
    }

    #[test]
    fn catalog_rejects_kind_mismatch_and_disallowed_template_source() {
        let producer = read_action("hot.keywords.query", "keyword");
        let search = ActionDef {
            id: ActionId::new("search.query"),
            title: "搜索".into(),
            description: String::new(),
            input: ActionInputSchema {
                fields: vec![ActionInputField {
                    key: "keyword".into(),
                    label: "关键词".into(),
                    kind: ValueKind::Text,
                    required: true,
                    allowed_sources: vec![InputSource::CurrentItem],
                }],
            },
            output: ActionOutputContract::default(),
            effect: ActionEffect::Read,
            binding_mode: crate::action::ActionBindingMode::Template,
        };
        let mut variable = VariableDef {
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
                layout: VariableTemplateLayout { columns: Some(4), max_items: Some(40), max_rows: Some(10) },
                label_field: Some("keyword".into()),
                target: VariableTemplateTarget::Action {
                    action_id: ActionId::new("search.query"),
                    input_bindings: BTreeMap::from([(
                        "keyword".into(),
                        VariableInputBinding::Literal { value: serde_json::json!("电影") },
                    )]),
                },
            }],
        };
        let mut catalog = OrchestrationCatalog { actions: vec![producer, search], entrypoints: vec![], variables: vec![variable.clone()] };
        let codes: Vec<_> = catalog.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"template_input_source_not_allowed".to_string()));
        variable.fields[0].kind = ValueKind::Number;
        variable.templates[0].target = VariableTemplateTarget::Action {
            action_id: ActionId::new("search.query"),
            input_bindings: BTreeMap::from([(
                "keyword".into(),
                VariableInputBinding::ItemField { key: "keyword".into() },
            )]),
        };
        catalog.variables = vec![variable];
        let codes: Vec<_> = catalog.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"variable_field_kind_mismatch".to_string()));
    }
}
