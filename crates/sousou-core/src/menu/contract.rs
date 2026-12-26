//! Stage-0 frozen menu-document contract for the menu line.
//!
//! Pages and buttons are independent objects. A button belongs to a page for
//! layout and binds exactly one of: page target, action object, external URL,
//! or dynamic-variable template group. `p:<button_key>` derived pages are gone.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::action::{ContractViolation, OrchestrationCatalog};
use crate::ids::{ActionId, ButtonId, PageId, is_valid_button_id, is_valid_page_id};

use super::{Rule, StyleValue};

/// New menu-document schema version (old v4 `MenuDoc` is still present in
/// `menu::doc` for migration; this contract is the target model).
pub const MENU_CONTRACT_SCHEMA_VERSION: u32 = 5;

fn default_schema_version() -> u32 {
    MENU_CONTRACT_SCHEMA_VERSION
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuDoc {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// `/start` 第二条提示消息的输入框占位/提示文本；页面正文归 `/start` 页面对象。
    #[serde(default)]
    pub start_hint_text: String,
    /// Independent page objects keyed by their stable page id.
    #[serde(default)]
    pub pages: BTreeMap<PageId, PageDoc>,
    /// Independent button objects. Display order is determined by page_id,
    /// slot/order and id; a button never owns or derives a page id.
    #[serde(default)]
    pub buttons: Vec<ButtonDoc>,
}

impl Default for MenuDoc {
    fn default() -> Self {
        Self {
            schema_version: MENU_CONTRACT_SCHEMA_VERSION,
            start_hint_text: String::new(),
            pages: BTreeMap::new(),
            buttons: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageDoc {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body_template: String,
    #[serde(default)]
    pub inserted_variables: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for PageDoc {
    fn default() -> Self {
        Self {
            title: String::new(),
            body_template: String::new(),
            inserted_variables: Vec::new(),
            enabled: true,
        }
    }
}

impl PageDoc {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }
}

/// What a button does. There is no variable option here: variable buttons are
/// created from the phone's `内联变量` menu and are represented by
/// `ButtonBinding::Variable` (a variable-template group), not a trigger type.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ButtonBinding {
    #[default]
    Unbound,
    Page {
        page_id: PageId,
    },
    Action {
        action_id: ActionId,
    },
    Url {
        url: String,
    },
    Variable {
        variable_key: String,
        template_key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonDoc {
    pub id: ButtonId,
    pub page_id: PageId,
    pub label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub slot: i32,
    #[serde(default)]
    pub order: i32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub style: BTreeMap<String, StyleValue>,
    #[serde(default)]
    pub rule: Option<Rule>,
    #[serde(default)]
    pub binding: ButtonBinding,
}

impl ButtonDoc {
    pub fn new(
        id: impl Into<ButtonId>,
        page_id: impl Into<PageId>,
        label: impl Into<String>,
        binding: ButtonBinding,
    ) -> Self {
        Self {
            id: id.into(),
            page_id: page_id.into(),
            label: label.into(),
            icon: String::new(),
            slot: 0,
            order: 0,
            enabled: true,
            style: BTreeMap::new(),
            rule: None,
            binding,
        }
    }
}

impl MenuDoc {
    pub fn page(&self, id: &PageId) -> Option<&PageDoc> {
        self.pages.get(id)
    }

    /// Buttons of one page in deterministic display order.
    pub fn buttons_of_page(&self, page_id: &PageId) -> Vec<&ButtonDoc> {
        let mut rows: Vec<&ButtonDoc> = self
            .buttons
            .iter()
            .filter(|b| &b.page_id == page_id)
            .collect();
        rows.sort_by(|a, b| {
            (a.slot, a.order, a.id.as_str()).cmp(&(b.slot, b.order, b.id.as_str()))
        });
        rows
    }

    /// Cross-object validation. Page references may be multiple/mutual/cross
    /// command; only self-reference is rejected. Command entrypoints may target
    /// a menu page that has not been created yet (before `引用回复`), so page
    /// existence is not required for entrypoints here.
    pub fn validate(&self, catalog: &OrchestrationCatalog) -> Vec<ContractViolation> {
        let mut out = Vec::new();
        if self.schema_version != MENU_CONTRACT_SCHEMA_VERSION {
            out.push(ContractViolation::new(
                "unsupported_menu_schema_version",
                "schema_version",
                format!(
                    "expected schema_version {}, got {}",
                    MENU_CONTRACT_SCHEMA_VERSION, self.schema_version
                ),
            ));
        }

        let variable_keys: BTreeSet<&str> =
            catalog.variables.iter().map(|v| v.key.as_str()).collect();
        for (page_id, page) in &self.pages {
            let path = format!("pages[{}]", page_id);
            if !is_valid_page_id(page_id.as_str()) {
                out.push(ContractViolation::new(
                    "invalid_page_id",
                    format!("{path}.page_id"),
                    format!("invalid page id `{page_id}`"),
                ));
            }
            let mut inserted = BTreeSet::new();
            for (idx, key) in page.inserted_variables.iter().enumerate() {
                if !inserted.insert(key.as_str()) {
                    out.push(ContractViolation::new(
                        "duplicate_inserted_variable",
                        format!("{path}.inserted_variables[{idx}]"),
                        format!("duplicate inserted variable `{key}`"),
                    ));
                }
                if !variable_keys.contains(key.as_str()) {
                    out.push(ContractViolation::new(
                        "unknown_inserted_variable",
                        format!("{path}.inserted_variables[{idx}]"),
                        format!("variable `{key}` is not declared in catalog"),
                    ));
                }
            }
        }

        let mut button_ids = BTreeSet::new();
        for (idx, button) in self.buttons.iter().enumerate() {
            let path = format!("buttons[{idx}]");
            if !is_valid_button_id(button.id.as_str()) {
                out.push(ContractViolation::new(
                    "invalid_button_id",
                    format!("{path}.id"),
                    format!("invalid button id `{}`", button.id),
                ));
            }
            if !button_ids.insert(button.id.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_button_id",
                    format!("{path}.id"),
                    format!("duplicate button id `{}`", button.id),
                ));
            }
            if !self.pages.contains_key(&button.page_id) {
                out.push(ContractViolation::new(
                    "button_page_missing",
                    format!("{path}.page_id"),
                    format!("button belongs to unknown page `{}`", button.page_id),
                ));
            }
            if button.label.trim().is_empty() {
                out.push(ContractViolation::new(
                    "empty_button_label",
                    format!("{path}.label"),
                    "button label cannot be empty",
                ));
            }
            match &button.binding {
                ButtonBinding::Unbound => {
                    out.push(ContractViolation::new(
                        "unbound_button",
                        format!("{path}.binding"),
                        "button has no trigger binding",
                    ));
                }
                ButtonBinding::Page { page_id } => {
                    if !self.pages.contains_key(page_id) {
                        out.push(ContractViolation::new(
                            "button_target_page_missing",
                            format!("{path}.binding.page_id"),
                            format!("button targets unknown page `{page_id}`"),
                        ));
                    }
                    if page_id == &button.page_id {
                        out.push(ContractViolation::new(
                            "self_referencing_page_button",
                            format!("{path}.binding.page_id"),
                            "a page button cannot target its own page",
                        ));
                    }
                }
                ButtonBinding::Action { action_id } => match catalog.action(action_id) {
                    None => out.push(ContractViolation::new(
                        "button_action_missing",
                        format!("{path}.binding.action_id"),
                        format!("button targets unknown action `{action_id}`"),
                    )),
                    Some(action) if action.binding_mode != crate::action::ActionBindingMode::Direct => {
                        out.push(ContractViolation::new(
                            "button_action_not_direct",
                            format!("{path}.binding.action_id"),
                            format!(
                                "action `{action_id}` is {:?} and cannot be bound as a plain MenuDoc action button",
                                action.binding_mode
                            ),
                        ));
                    }
                    Some(_) => {}
                },
                ButtonBinding::Url { url } => {
                    if url.trim().is_empty() || url::Url::parse(url).is_err() {
                        out.push(ContractViolation::new(
                            "invalid_button_url",
                            format!("{path}.binding.url"),
                            format!("invalid button URL `{url}`"),
                        ));
                    }
                }
                ButtonBinding::Variable {
                    variable_key,
                    template_key,
                } => match catalog.variable(variable_key) {
                    None => out.push(ContractViolation::new(
                        "button_variable_missing",
                        format!("{path}.binding.variable_key"),
                        format!("button variable `{variable_key}` is not declared"),
                    )),
                    Some(variable) => {
                        let inserted_on_owner = self
                            .pages
                            .get(&button.page_id)
                            .is_some_and(|page| page.inserted_variables.iter().any(|k| k == variable_key));
                        if !inserted_on_owner {
                            out.push(ContractViolation::new(
                                "variable_button_variable_not_inserted",
                                format!("{path}.binding.variable_key"),
                                format!(
                                    "variable `{variable_key}` must be inserted on page `{}` before it can own a variable button",
                                    button.page_id
                                ),
                            ));
                        }
                        if !variable.templates.iter().any(|t| t.key == *template_key) {
                            out.push(ContractViolation::new(
                                    "button_template_missing",
                                    format!("{path}.binding.template_key"),
                                    format!(
                                        "template `{template_key}` is not declared by variable `{variable_key}`"
                                    ),
                                ));
                        }
                    }
                },
            }
        }
        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{
        ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract, OrchestrationCatalog,
    };

    fn catalog() -> OrchestrationCatalog {
        OrchestrationCatalog {
            actions: vec![
                ActionDef {
                    id: ActionId::new("wallet.withdraw.request"),
                    title: "申请提现".into(),
                    description: String::new(),
                    input: ActionInputSchema::default(),
                    output: ActionOutputContract::default(),
                    effect: ActionEffect::Write,
                    binding_mode: crate::action::ActionBindingMode::Direct,
                },
                ActionDef {
                    id: ActionId::new("earn.badge.claim"),
                    title: "领取奖励".into(),
                    description: String::new(),
                    input: ActionInputSchema::default(),
                    output: ActionOutputContract::default(),
                    effect: ActionEffect::Write,
                    binding_mode: crate::action::ActionBindingMode::Direct,
                },
            ],
            entrypoints: vec![],
            variables: vec![],
        }
    }

    #[test]
    fn mutual_page_references_are_allowed_but_self_reference_is_not() {
        let mut doc = MenuDoc::default();
        doc.pages
            .insert(PageId::new("cmd:bot:start"), PageDoc::new("开始"));
        doc.pages
            .insert(PageId::new("page:a"), PageDoc::new("页面 A"));
        doc.pages
            .insert(PageId::new("page:b"), PageDoc::new("页面 B"));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:a-to-b"),
            PageId::new("page:a"),
            "去 B",
            ButtonBinding::Page {
                page_id: PageId::new("page:b"),
            },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:b-to-a"),
            PageId::new("page:b"),
            "回 A",
            ButtonBinding::Page {
                page_id: PageId::new("page:a"),
            },
        ));
        assert!(
            doc.validate(&catalog()).is_empty(),
            "{:?}",
            doc.validate(&catalog())
        );

        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:self"),
            PageId::new("page:a"),
            "回自己",
            ButtonBinding::Page {
                page_id: PageId::new("page:a"),
            },
        ));
        let codes: Vec<_> = doc
            .validate(&catalog())
            .into_iter()
            .map(|v| v.code)
            .collect();
        assert!(codes.contains(&"self_referencing_page_button".to_string()));
    }

    #[test]
    fn multiple_references_and_cross_command_targets_are_allowed() {
        let mut doc = MenuDoc::default();
        doc.pages
            .insert(PageId::new("cmd:bot:start"), PageDoc::new("开始"));
        doc.pages
            .insert(PageId::new("cmd:bot:help"), PageDoc::new("帮助"));
        doc.pages
            .insert(PageId::new("page:a"), PageDoc::new("页面 A"));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:start-to-a"),
            PageId::new("cmd:bot:start"),
            "去 A",
            ButtonBinding::Page {
                page_id: PageId::new("page:a"),
            },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:help-to-a"),
            PageId::new("cmd:bot:help"),
            "去 A",
            ButtonBinding::Page {
                page_id: PageId::new("page:a"),
            },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:a-to-help"),
            PageId::new("page:a"),
            "回帮助",
            ButtonBinding::Page {
                page_id: PageId::new("cmd:bot:help"),
            },
        ));
        assert!(
            doc.validate(&catalog()).is_empty(),
            "{:?}",
            doc.validate(&catalog())
        );
    }

    #[test]
    fn action_url_variable_bindings_validate_references() {
        let mut doc = MenuDoc::default();
        doc.pages
            .insert(PageId::new("cmd:bot:start"), PageDoc::new("开始"));
        doc.pages
            .insert(PageId::new("page:a"), PageDoc::new("页面 A"));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:action"),
            PageId::new("cmd:bot:start"),
            "领取奖励",
            ButtonBinding::Action {
                action_id: ActionId::new("earn.badge.claim"),
            },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:url"),
            PageId::new("cmd:bot:start"),
            "官方频道",
            ButtonBinding::Url {
                url: "https://t.me/example".into(),
            },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:bad-url"),
            PageId::new("cmd:bot:start"),
            "坏链接",
            ButtonBinding::Url {
                url: "not a url".into(),
            },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:bad-action"),
            PageId::new("cmd:bot:start"),
            "未知动作",
            ButtonBinding::Action {
                action_id: ActionId::new("missing.action"),
            },
        ));
        doc.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:unbound"),
            PageId::new("cmd:bot:start"),
            "未绑定",
            ButtonBinding::Unbound,
        ));
        let codes: Vec<_> = doc
            .validate(&catalog())
            .into_iter()
            .map(|v| v.code)
            .collect();
        assert!(codes.contains(&"invalid_button_url".to_string()));
        assert!(codes.contains(&"button_action_missing".to_string()));
        assert!(codes.contains(&"unbound_button".to_string()));
        assert!(codes.contains(&"button_variable_missing".to_string()) == false);
    }

    #[test]
    fn old_derived_page_ids_are_rejected_and_doc_roundtrips() {
        let mut doc = MenuDoc::default();
        doc.pages
            .insert(PageId::new("p:nspFMd2yNKPG"), PageDoc::new("旧内部页"));
        let codes: Vec<_> = doc
            .validate(&catalog())
            .into_iter()
            .map(|v| v.code)
            .collect();
        assert!(codes.contains(&"invalid_page_id".to_string()));

        let mut clean = MenuDoc::default();
        clean
            .pages
            .insert(PageId::new("cmd:bot:start"), PageDoc::new("开始"));
        clean.buttons.push(ButtonDoc::new(
            ButtonId::new("btn:a"),
            PageId::new("cmd:bot:start"),
            "领取",
            ButtonBinding::Action {
                action_id: ActionId::new("earn.badge.claim"),
            },
        ));
        let raw = serde_json::to_string(&clean).unwrap();
        assert_eq!(serde_json::from_str::<MenuDoc>(&raw).unwrap(), clean);
    }

    #[test]
    fn unknown_old_fields_are_rejected() {
        let raw = r#"{"schema_version":5,"pages":{"page:a":{"title":"A","source":"page_entry"}},"buttons":[]}"#;
        assert!(serde_json::from_str::<MenuDoc>(raw).is_err());
    }
}
