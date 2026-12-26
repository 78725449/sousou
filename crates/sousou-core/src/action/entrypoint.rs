//! Frozen command-entry contract for the command line.

use serde::{Deserialize, Serialize};

use crate::action::ContractViolation;
use crate::ids::{ActionId, PageId, is_valid_action_id, is_valid_page_id};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryScope {
    Bot,
    Channel,
    Group,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    Menu,
    Flow,
    #[default]
    Utility,
}

/// A command is only a route. Its target is either a page object or an action
/// object; it never carries its own business implementation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EntryTarget {
    Page { page_id: PageId },
    Action { action_id: ActionId },
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntrypointSpec {
    /// Slash command without `/`, lowercase ASCII + digits + `_`, <= 32 chars.
    pub command: String,
    #[serde(default)]
    pub title: String,
    pub scope: EntryScope,
    #[serde(default)]
    pub kind: CommandKind,
    #[serde(default)]
    pub admin_only: bool,
    #[serde(default = "default_true")]
    pub published: bool,
    #[serde(default)]
    pub order: u32,
    /// Additional slash-command names that route to this same entrypoint.
    /// Aliases never appear in the menu tree or Telegram command projection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub target: EntryTarget,
}

impl EntrypointSpec {
    pub fn validate(&self) -> Vec<ContractViolation> {
        let mut out = Vec::new();
        let base = format!("entrypoints[{}:{:?}]", self.command, self.scope);
        if !valid_command(self.command.as_str()) {
            out.push(ContractViolation::new(
                "invalid_command",
                format!("{base}.command"),
                format!("invalid command name `{}`", self.command),
            ));
        }
        if self.title.trim().is_empty() {
            out.push(ContractViolation::new(
                "missing_entrypoint_title",
                format!("{base}.title"),
                "entrypoint title cannot be empty",
            ));
        }
        let mut seen_aliases = std::collections::BTreeSet::new();
        for (idx, alias) in self.aliases.iter().enumerate() {
            if !valid_command(alias.as_str()) {
                out.push(ContractViolation::new(
                    "invalid_command_alias",
                    format!("{base}.aliases[{idx}]"),
                    format!("invalid command alias `{alias}`"),
                ));
            }
            if alias == &self.command {
                out.push(ContractViolation::new(
                    "alias_equals_command",
                    format!("{base}.aliases[{idx}]"),
                    "command alias must differ from the canonical command",
                ));
            }
            if !seen_aliases.insert(alias.as_str()) {
                out.push(ContractViolation::new(
                    "duplicate_command_alias",
                    format!("{base}.aliases[{idx}]"),
                    format!("duplicate command alias `{alias}`"),
                ));
            }
        }
        if self.admin_only && self.scope != EntryScope::Group {
            out.push(ContractViolation::new(
                "admin_only_requires_group",
                format!("{base}.admin_only"),
                "admin_only only applies to group entrypoints",
            ));
        }
        match &self.target {
            EntryTarget::Page { page_id } => {
                if !is_valid_page_id(page_id.as_str()) {
                    out.push(ContractViolation::new(
                        "invalid_page_id",
                        format!("{base}.target.page_id"),
                        format!("invalid page id `{page_id}`"),
                    ));
                }
                if self.kind != CommandKind::Menu && self.kind != CommandKind::Utility {
                    out.push(ContractViolation::new(
                        "flow_command_requires_action_target",
                        format!("{base}.target"),
                        "flow command must target an action",
                    ));
                }
            }
            EntryTarget::Action { action_id } => {
                if self.scope == EntryScope::Channel {
                    out.push(ContractViolation::new(
                        "channel_action_unsupported",
                        format!("{base}.target"),
                        "channel commands cannot target actions",
                    ));
                }
                if !is_valid_action_id(action_id.as_str()) {
                    out.push(ContractViolation::new(
                        "invalid_action_id",
                        format!("{base}.target.action_id"),
                        format!("invalid action id `{action_id}`"),
                    ));
                }
                if self.kind == CommandKind::Menu {
                    out.push(ContractViolation::new(
                        "menu_command_requires_page_target",
                        format!("{base}.target"),
                        "menu command must target a page",
                    ));
                }
            }
        }
        out
    }

    /// Stable uniqueness key inside a command catalog.
    pub fn uniqueness_key(&self) -> String {
        format!("{:?}:{}", self.scope, self.command)
    }
}

fn valid_command(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_command_targets_page_and_roundtrips() {
        let ep = EntrypointSpec {
            command: "start".into(),
            title: "打开导航".into(),
            scope: EntryScope::Bot,
            kind: CommandKind::Menu,
            admin_only: false,
            published: true,
            order: 10,
            aliases: Vec::new(),
            target: EntryTarget::Page {
                page_id: PageId::new("cmd:bot:start"),
            },
        };
        assert!(ep.validate().is_empty(), "{:?}", ep.validate());
        let raw = serde_json::to_string(&ep).unwrap();
        assert_eq!(serde_json::from_str::<EntrypointSpec>(&raw).unwrap(), ep);
    }

    #[test]
    fn menu_command_cannot_target_action() {
        let ep = EntrypointSpec {
            command: "bad".into(),
            title: "bad".into(),
            scope: EntryScope::Bot,
            kind: CommandKind::Menu,
            admin_only: false,
            published: true,
            order: 0,
            aliases: Vec::new(),
            target: EntryTarget::Action {
                action_id: ActionId::new("wallet.withdraw.request"),
            },
        };
        let codes: Vec<_> = ep.validate().into_iter().map(|v| v.code).collect();
        assert!(codes.contains(&"menu_command_requires_page_target".to_string()));
    }

    #[test]
    fn flow_command_may_target_action() {
        let ep = EntrypointSpec {
            command: "report".into(),
            title: "举报".into(),
            scope: EntryScope::Bot,
            kind: CommandKind::Flow,
            admin_only: false,
            published: true,
            order: 0,
            aliases: Vec::new(),
            target: EntryTarget::Action {
                action_id: ActionId::new("report.create"),
            },
        };
        assert!(ep.validate().is_empty(), "{:?}", ep.validate());
    }
}
