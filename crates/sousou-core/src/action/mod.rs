//! Stage-0 frozen contract for the action line.
//!
//! The action registry is the single source of executable capabilities.
//! Commands and menu buttons only reference `ActionId`; they never implement
//! API calls or carry a second action-parameter UI layer.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::ids::{ActionId, is_valid_action_id};

pub mod catalog;
pub mod entrypoint;
pub mod variable;

pub use catalog::OrchestrationCatalog;
pub use entrypoint::{CommandKind, EntryScope, EntryTarget, EntrypointSpec};
pub use variable::{
    VariableDef, VariableField, VariableInputBinding, VariableTemplate, VariableTemplateLayout,
    VariableTemplateTarget,
};

/// One structured validation failure. `code` is stable for tests and CI gates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContractViolation {
    pub code: String,
    pub path: String,
    pub message: String,
}

impl ContractViolation {
    pub fn new(
        code: impl Into<String>,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            path: path.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionEffect {
    Read,
    Write,
    Payment,
    External,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
}

/// Value shape shared by action inputs, outputs and variable fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueKind {
    Text,
    Number,
    Bool,
    Select { options: Vec<SelectOption> },
}

impl ValueKind {
    fn validate(&self, path: &str, out: &mut Vec<ContractViolation>) {
        if let Self::Select { options } = self {
            if options.is_empty() {
                out.push(ContractViolation::new(
                    "empty_select_options",
                    path,
                    "select value kind must declare at least one option",
                ));
                return;
            }
            let mut seen = std::collections::BTreeSet::new();
            for option in options {
                if option.value.trim().is_empty() {
                    out.push(ContractViolation::new(
                        "empty_select_value",
                        path,
                        "select option value cannot be empty",
                    ));
                }
                if option.label.trim().is_empty() {
                    out.push(ContractViolation::new(
                        "empty_select_label",
                        path,
                        "select option label cannot be empty",
                    ));
                }
                if !seen.insert(option.value.as_str()) {
                    out.push(ContractViolation::new(
                        "duplicate_select_value",
                        path,
                        format!("duplicate select value `{}`", option.value),
                    ));
                }
            }
        }
    }
}
/// Allowed sources for a value entering an action. There is no `input_flow`
/// field in this contract; interactive multi-step collection belongs to the
/// action's own input handler, not to menu configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputSource {
    Literal,
    CurrentItem,
    UserInput,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionInputField {
    pub key: String,
    pub label: String,
    pub kind: ValueKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub allowed_sources: Vec<InputSource>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionInputSchema {
    #[serde(default)]
    pub fields: Vec<ActionInputField>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionOutputKind {
    Data,
    Page,
    Text,
    Url,
    StateChange,
    #[default]
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionOutputField {
    pub key: String,
    pub label: String,
    pub kind: ValueKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionOutputContract {
    #[serde(default)]
    pub kind: ActionOutputKind,
    #[serde(default)]
    pub fields: Vec<ActionOutputField>,
}

/// How an action may be used by MenuDoc authoring. This is separate from
/// runtime permission: dynamic result pages and commands may still invoke
/// `Internal` actions directly through the registry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionBindingMode {
    /// Can be selected directly as a MenuDoc action button.
    Direct,
    /// Can only be bound by a dynamic-variable template.
    Template,
    /// Can only be used as a variable producer.
    Producer,
    /// Only commands, action result pages, or runtime controls may invoke it.
    #[default]
    Internal,
}

/// Frozen action object definition. The executable handler is attached by the
/// action registry at runtime; this pure-data contract is serializable for the
/// admin schema and tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionDef {
    pub id: ActionId,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub input: ActionInputSchema,
    #[serde(default)]
    pub output: ActionOutputContract,
    pub effect: ActionEffect,
    #[serde(default)]
    pub binding_mode: ActionBindingMode,
}

impl ActionDef {
    pub fn validate(&self) -> Vec<ContractViolation> {
        let mut out = Vec::new();
        let base = format!("actions[{}]", self.id);
        if !is_valid_action_id(self.id.as_str()) {
            out.push(ContractViolation::new(
                "invalid_action_id",
                format!("{base}.id"),
                format!("invalid action id `{}`", self.id),
            ));
        }
        if self.title.trim().is_empty() {
            out.push(ContractViolation::new(
                "missing_action_title",
                format!("{base}.title"),
                "action title cannot be empty",
            ));
        }

        let mut seen_inputs = std::collections::BTreeSet::new();
        for (idx, field) in self.input.fields.iter().enumerate() {
            let path = format!("{base}.input.fields[{idx}]");
            if !valid_field_key(&field.key) {
                out.push(ContractViolation::new(
                    "invalid_input_key",
                    format!("{path}.key"),
                    format!("invalid input field key `{}`", field.key),
                ));
            }
            if !seen_inputs.insert(field.key.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_input_key",
                    format!("{path}.key"),
                    format!("duplicate input field key `{}`", field.key),
                ));
            }
            if field.label.trim().is_empty() {
                out.push(ContractViolation::new(
                    "missing_input_label",
                    format!("{path}.label"),
                    "input field label cannot be empty",
                ));
            }
            if field.allowed_sources.is_empty() {
                out.push(ContractViolation::new(
                    "input_field_no_source",
                    format!("{path}.allowed_sources"),
                    "input field must allow at least one source",
                ));
            }
            for (source_idx, source) in field.allowed_sources.iter().enumerate() {
                if field.allowed_sources[..source_idx].contains(source) {
                    out.push(ContractViolation::new(
                        "duplicate_input_source",
                        format!("{path}.allowed_sources[{source_idx}]"),
                        "input field allowed_sources contains a duplicate source",
                    ));
                }
            }
            field.kind.validate(&format!("{path}.kind"), &mut out);
        }

        let mut seen_outputs = std::collections::BTreeSet::new();
        for (idx, field) in self.output.fields.iter().enumerate() {
            let path = format!("{base}.output.fields[{idx}]");
            if !valid_field_key(&field.key) {
                out.push(ContractViolation::new(
                    "invalid_output_key",
                    format!("{path}.key"),
                    format!("invalid output field key `{}`", field.key),
                ));
            }
            if !seen_outputs.insert(field.key.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_output_key",
                    format!("{path}.key"),
                    format!("duplicate output field key `{}`", field.key),
                ));
            }
            if field.label.trim().is_empty() {
                out.push(ContractViolation::new(
                    "missing_output_label",
                    format!("{path}.label"),
                    "output field label cannot be empty",
                ));
            }
            field.kind.validate(&format!("{path}.kind"), &mut out);
        }
        if self.output.kind == ActionOutputKind::Data && self.output.fields.is_empty() {
            out.push(ContractViolation::new(
                "data_output_without_fields",
                format!("{base}.output.fields"),
                "a Data output must declare its fields",
            ));
        }
        if self.binding_mode == ActionBindingMode::Producer
            && self.output.kind != ActionOutputKind::Data
        {
            out.push(ContractViolation::new(
                "producer_requires_data_output",
                format!("{base}.binding_mode"),
                "a Producer action must declare a Data output",
            ));
        }
        out
    }
}

pub(crate) fn valid_field_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
}

/// Runtime session contract for actions that must collect follow-up user
/// messages. Only the action runtime and its own input handler interpret `step`
/// and `partial_inputs`; no flow DSL is exposed to menu configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingActionSession {
    pub action_id: ActionId,
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub partial_inputs: BTreeMap<String, Value>,
    pub prompt_message_id: i32,
    pub expires_at_unix_ms: u64,
}
#[cfg(test)]
mod tests {
    use super::*;

    fn valid_action() -> ActionDef {
        ActionDef {
            id: ActionId::new("wallet.withdraw.request"),
            title: "申请提现".into(),
            description: String::new(),
            input: ActionInputSchema {
                fields: vec![
                    ActionInputField {
                        key: "amount".into(),
                        label: "金额".into(),
                        kind: ValueKind::Number,
                        required: true,
                        allowed_sources: vec![InputSource::UserInput],
                    },
                    ActionInputField {
                        key: "address".into(),
                        label: "地址".into(),
                        kind: ValueKind::Text,
                        required: true,
                        allowed_sources: vec![InputSource::UserInput],
                    },
                ],
            },
            output: ActionOutputContract::default(),
            effect: ActionEffect::Write,
            binding_mode: ActionBindingMode::Direct,
        }
    }

    #[test]
    fn action_contract_roundtrip_and_validates() {
        let def = valid_action();
        let raw = serde_json::to_string(&def).unwrap();
        let back: ActionDef = serde_json::from_str(&raw).unwrap();
        assert_eq!(back, def);
        assert!(def.validate().is_empty(), "{:?}", def.validate());
    }

    #[test]
    fn action_contract_rejects_bad_input_and_data_without_fields() {
        let mut def = valid_action();
        def.id = ActionId::new("Bad:Id");
        def.input.fields[0].allowed_sources.clear();
        def.output.kind = ActionOutputKind::Data;
        let codes: Vec<_> = def.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"invalid_action_id".to_string()));
        assert!(codes.contains(&"input_field_no_source".to_string()));
        assert!(codes.contains(&"data_output_without_fields".to_string()));
    }

    #[test]
    fn pending_session_roundtrip() {
        let session = PendingActionSession {
            action_id: ActionId::new("wallet.withdraw.request"),
            step: "collect_amount".into(),
            partial_inputs: BTreeMap::from([("amount".into(), serde_json::json!(12.5))]),
            prompt_message_id: 42,
            expires_at_unix_ms: 1_800_000_000_000,
        };
        let raw = serde_json::to_string(&session).unwrap();
        assert_eq!(
            serde_json::from_str::<PendingActionSession>(&raw).unwrap(),
            session
        );
    }
}
