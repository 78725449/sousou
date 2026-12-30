//! Frozen projection consumed by the menu editor, command router and preview.
//! Contains only data; executable handlers live in the bot runtime registry.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::action::{ActionDef, ContractViolation, EntryTarget, EntrypointSpec};
use crate::ids::ActionId;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OrchestrationCatalog {
    #[serde(default)]
    pub actions: Vec<ActionDef>,
    #[serde(default)]
    pub entrypoints: Vec<EntrypointSpec>,
}

impl OrchestrationCatalog {
    pub fn action(&self, id: &ActionId) -> Option<&ActionDef> {
        self.actions.iter().find(|a| &a.id == id)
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
            let EntryTarget::Action { action_id } = &ep.target;
            if !actions.contains_key(action_id.as_str()) {
                out.push(ContractViolation::new(
                    "entrypoint_action_missing",
                    format!("entrypoints[{idx}].target.action_id"),
                    format!("entrypoint targets unknown action `{action_id}`"),
                ));
            }
        }


        out
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::{
        ActionEffect, ActionInputField, ActionInputSchema, ActionOutputContract, ActionOutputField,
        ActionOutputKind, CommandKind, EntryScope, InputSource, ValueKind,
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
        };
        assert!(catalog.validate().is_empty(), "{:?}", catalog.validate());

        catalog.entrypoints[0].target = EntryTarget::Action {
            action_id: ActionId::new("missing.action"),
        };
        let codes: Vec<_> = catalog.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"entrypoint_action_missing".to_string()));
    }

    #[test]
    fn catalog_rejects_duplicate_routes_and_unknown_action() {
        let mut catalog = OrchestrationCatalog {
            actions: vec![read_action("hot.keywords.query", "keyword")],
            entrypoints: vec![
                EntrypointSpec {
                    command: "hotkeys".into(),
                    title: "热搜".into(),
                    scope: EntryScope::Bot,
                    kind: CommandKind::Utility,
                    admin_only: false,
                    published: true,
                    order: 1,
                    aliases: vec!["hot".into()],
                    target: EntryTarget::Action {
                        action_id: ActionId::new("hot.keywords.query"),
                    },
                },
                EntrypointSpec {
                    command: "hot".into(),
                    title: "热搜别名".into(),
                    scope: EntryScope::Bot,
                    kind: CommandKind::Utility,
                    admin_only: false,
                    published: true,
                    order: 2,
                    aliases: vec!["hot".into()],
                    target: EntryTarget::Action {
                        action_id: ActionId::new("hot.keywords.query"),
                    },
                },
            ],
        };
        let codes: Vec<_> = catalog.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"duplicate_entrypoint_route".to_string()), "{codes:?}");
        catalog.entrypoints.clear();
        catalog.actions.clear();
        let codes: Vec<_> = catalog.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.is_empty(), "{codes:?}");
    }
}
