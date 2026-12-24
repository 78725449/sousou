use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::action::{ActionRef, ActionVerb};
use super::rule::Rule;
use super::style::StyleValue;
use super::{MENU_SCHEMA_VERSION, MAX_MENU_DEPTH, ROOT_PAGE_KEY};

fn schema_version() -> u32 {
    MENU_SCHEMA_VERSION
}

fn default_true() -> bool {
    true
}

fn root_page() -> String {
    ROOT_PAGE_KEY.to_string()
}

pub type PageKey = String;
pub type NodeKey = String;
pub type ActionKey = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuDoc {
    #[serde(default = "schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub root_text: String,
    /// /start 第二条提示消息的正文模板覆盖（空串使用内置 `start_hint` 模板）。
    #[serde(default)]
    pub start_hint_text: String,
    #[serde(default)]
    pub pages: BTreeMap<PageKey, PageDoc>,
    #[serde(default)]
    pub nodes: Vec<PlacementNode>,
    #[serde(default)]
    pub actions: BTreeMap<ActionKey, ActionRef>,
}

impl Default for MenuDoc {
    fn default() -> Self {
        Self {
            schema_version: MENU_SCHEMA_VERSION,
            root_text: String::new(),
            start_hint_text: String::new(),
            pages: BTreeMap::new(),
            nodes: Vec::new(),
            actions: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageDoc {
    pub page_key: PageKey,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body_template: String,
    #[serde(default)]
    pub blocks: Vec<BlockInstance>,
    #[serde(default)]
    pub allowed_variables: Vec<String>,
    #[serde(default)]
    pub scope_theme: Option<String>,
    #[serde(default)]
    pub style: BTreeMap<String, StyleValue>,
    #[serde(default)]
    pub rule: Option<Rule>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl PageDoc {
    pub fn new(page_key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            page_key: page_key.into(),
            title: title.into(),
            body_template: String::new(),
            blocks: Vec::new(),
            allowed_variables: Vec::new(),
            scope_theme: None,
            style: BTreeMap::new(),
            rule: None,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockInstance {
    #[serde(default)]
    pub key: String,
    pub block_key: String,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub style: BTreeMap<String, StyleValue>,
    #[serde(default)]
    pub rule: Option<Rule>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerKind {
    Inline,
    NewMessage,
    Url,
    Webapp,
}

impl Default for TriggerKind {
    fn default() -> Self {
        Self::Inline
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlacementNode {
    pub node_key: NodeKey,
    #[serde(default = "root_page")]
    pub page_key: PageKey,
    #[serde(default)]
    pub slot: i32,
    #[serde(default)]
    pub order: i32,
    pub label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub trigger: TriggerKind,
    #[serde(default)]
    pub action_key: Option<ActionKey>,
    #[serde(default)]
    pub style: BTreeMap<String, StyleValue>,
    #[serde(default)]
    pub rule: Option<Rule>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl PlacementNode {
    pub fn new(
        node_key: impl Into<String>,
        page_key: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            node_key: node_key.into(),
            page_key: page_key.into(),
            slot: 0,
            order: 0,
            label: label.into(),
            icon: String::new(),
            trigger: TriggerKind::Inline,
            action_key: None,
            style: BTreeMap::new(),
            rule: None,
            enabled: true,
        }
    }

    pub fn display_label(&self) -> String {
        let icon = self.icon.trim();
        let label = self.label.trim();
        if icon.is_empty() {
            label.to_string()
        } else if label.is_empty() {
            icon.to_string()
        } else {
            format!("{icon} {label}")
        }
    }

    pub fn button_style(&self) -> &str {
        self.style
            .get("button_style")
            .and_then(StyleValue::as_str)
            .unwrap_or("default")
    }
}

pub fn internal_page_key(node_key: &str) -> String {
    format!("p:{node_key}")
}

pub fn node_key_from_internal_page(page_key: &str) -> Option<&str> {
    page_key.strip_prefix("p:")
}

impl MenuDoc {
    pub fn page(&self, page_key: &str) -> Option<&PageDoc> {
        self.pages.get(page_key)
    }

    pub fn page_mut(&mut self, page_key: &str) -> Option<&mut PageDoc> {
        self.pages.get_mut(page_key)
    }

    pub fn ensure_page(&mut self, page_key: &str, title: &str) -> &mut PageDoc {
        if !self.pages.contains_key(page_key) {
            let title = if title.is_empty() { page_key } else { title };
            self.pages
                .insert(page_key.to_string(), PageDoc::new(page_key, title));
        }
        self.pages.get_mut(page_key).expect("page inserted")
    }

    pub fn find_node(&self, node_key: &str) -> Option<&PlacementNode> {
        self.nodes.iter().find(|n| n.node_key == node_key)
    }

    pub fn find_node_mut(&mut self, node_key: &str) -> Option<&mut PlacementNode> {
        self.nodes.iter_mut().find(|n| n.node_key == node_key)
    }

    pub fn find_action(&self, action_key: &str) -> Option<&ActionRef> {
        self.actions.get(action_key)
    }

    pub fn node_action(&self, node: &PlacementNode) -> Option<&ActionRef> {
        node.action_key
            .as_deref()
            .and_then(|k| self.find_action(k))
    }

    pub fn children_of(&self, page_key: &str) -> Vec<&PlacementNode> {
        let mut out: Vec<&PlacementNode> = self
            .nodes
            .iter()
            .filter(|n| n.page_key == page_key)
            .collect();
        out.sort_by(|a, b| {
            (a.slot, a.order, a.node_key.as_str()).cmp(&(b.slot, b.order, b.node_key.as_str()))
        });
        out
    }

    pub fn has_children(&self, node_key: &str) -> bool {
        let pk = internal_page_key(node_key);
        self.pages.contains_key(&pk) || self.nodes.iter().any(|n| n.page_key == pk)
    }

    pub fn is_container(&self, node_key: &str) -> bool {
        self.has_children(node_key)
    }

    pub fn depth_of_node(&self, node_key: &str) -> usize {
        let Some(mut node) = self.find_node(node_key) else {
            return 0;
        };
        let mut depth = 1usize;
        let mut page = node.page_key.as_str();
        let mut guard = 0usize;
        while page != ROOT_PAGE_KEY && guard < 16 {
            guard += 1;
            let Some(parent_key) = node_key_from_internal_page(page) else {
                break;
            };
            let Some(parent) = self.find_node(parent_key) else {
                break;
            };
            depth += 1;
            node = parent;
            page = node.page_key.as_str();
        }
        depth.min(MAX_MENU_DEPTH + 1)
    }

    pub fn page_depth(&self, page_key: &str) -> usize {
        if page_key == ROOT_PAGE_KEY {
            return 0;
        }
        node_key_from_internal_page(page_key)
            .map(|k| self.depth_of_node(k))
            .unwrap_or(0)
    }

    pub fn next_action_key(&self, seed: &str) -> String {
        let mut i = 0usize;
        loop {
            let candidate = super::short_key_from_seed(&format!("{seed}:{i}"), 'x');
            if !self.actions.contains_key(&candidate) {
                return candidate;
            }
            i += 1;
        }
    }

    pub fn next_node_key(&self, seed: &str) -> String {
        let mut i = 0usize;
        loop {
            let candidate = super::short_key_from_seed(&format!("{seed}:{i}"), 'n');
            if self.find_node(&candidate).is_none() {
                return candidate;
            }
            i += 1;
        }
    }

    pub fn inherited_scope_theme(&self, page_key: &str) -> Option<String> {
        if page_key == ROOT_PAGE_KEY {
            return None;
        }
        if let Some(page) = self.pages.get(page_key) {
            if page.scope_theme.is_some() {
                return page.scope_theme.clone();
            }
        }
        let parent_node =
            node_key_from_internal_page(page_key).and_then(|k| self.find_node(k));
        if let Some(parent) = parent_node {
            if let Some(action) = parent
                .action_key
                .as_deref()
                .and_then(|k| self.actions.get(k))
            {
                return Some(action.module_key.clone());
            }
            return self.inherited_scope_theme(&parent.page_key);
        }
        None
    }

    pub fn validate_system_nav_available(&self, action: &ActionRef) -> bool {
        action.verb == ActionVerb::NavBack || action.verb == ActionVerb::NavHome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_doc_roundtrips_and_computes_depth() {
        let mut doc = MenuDoc::default();
        doc.ensure_page("root", "根菜单");
        let mut a = PlacementNode::new("n1", "root", "发现");
        a.action_key = Some("x1".into());
        doc.nodes.push(a);
        doc.actions
            .insert("x1".into(), ActionRef::open_page("x1", "discover", "discover"));
        let mut b = PlacementNode::new("n2", internal_page_key("n1"), "子按钮");
        b.action_key = Some("x2".into());
        doc.nodes.push(b);
        doc.actions
            .insert("x2".into(), ActionRef::nav("x2", ActionVerb::NavHome));
        let json = serde_json::to_string(&doc).unwrap();
        let back: MenuDoc = serde_json::from_str(&json).unwrap();
        assert_eq!(back, doc);
        assert_eq!(back.depth_of_node("n1"), 1);
        assert_eq!(back.depth_of_node("n2"), 2);
    }

    #[test]
    fn short_key_is_stable_and_bounded() {
        let k = super::super::short_key_from_seed("discover:main", 'n');
        assert!(super::super::is_valid_short_key(&k));
        assert_eq!(k.len(), 12);
        assert_eq!(k, super::super::short_key_from_seed("discover:main", 'n'));
    }
}
