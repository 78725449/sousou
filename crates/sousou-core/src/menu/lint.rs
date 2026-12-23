use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::action::{ActionRef, ActionVerb};
use super::doc::{internal_page_key, node_key_from_internal_page, MenuDoc};
use super::{is_valid_short_key, MAX_CALLBACK_BYTES, MAX_MENU_DEPTH, ROOT_PAGE_KEY};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleView {
    pub key: String,
    pub title: String,
    pub theme: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetView {
    pub module_key: String,
    pub theme: String,
    pub verb: ActionVerb,
    pub target: String,
    pub title: String,
    pub status: String,
    pub custom_target: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockView {
    pub module_key: String,
    pub block_key: String,
    pub title: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryView {
    #[serde(default)]
    pub modules: Vec<ModuleView>,
    #[serde(default)]
    pub targets: Vec<TargetView>,
    #[serde(default)]
    pub blocks: Vec<BlockView>,
    #[serde(default)]
    pub page_variables: BTreeMap<String, Vec<String>>,
}

impl RegistryView {
    pub fn module(&self, key: &str) -> Option<&ModuleView> {
        self.modules.iter().find(|m| m.key == key)
    }

    pub fn target(&self, module_key: &str, verb: ActionVerb, target: &str) -> Option<&TargetView> {
        self.targets
            .iter()
            .find(|t| t.module_key == module_key && t.verb == verb && t.target == target)
    }

    pub fn has_block(&self, block_key: &str) -> bool {
        self.blocks.iter().any(|b| b.block_key == block_key)
    }

    pub fn allowed_variables(&self, page_key: &str, page_vars: &[String]) -> Vec<String> {
        let mut set: BTreeSet<String> = page_vars.iter().cloned().collect();
        if let Some(extra) = self.page_variables.get(page_key) {
            set.extend(extra.iter().cloned());
        }
        set.into_iter().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintIssue {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub node_key: Option<String>,
    #[serde(default)]
    pub action_key: Option<String>,
    #[serde(default)]
    pub page_key: Option<String>,
    #[serde(default)]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintReport {
    #[serde(default)]
    pub errors: Vec<LintIssue>,
    #[serde(default)]
    pub warnings: Vec<LintIssue>,
}

impl LintReport {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn push_error(
        &mut self,
        code: &str,
        message: impl Into<String>,
        node_key: Option<&str>,
        action_key: Option<&str>,
        page_key: Option<&str>,
        fix: Option<&str>,
    ) {
        self.errors.push(LintIssue {
            code: code.into(),
            message: message.into(),
            node_key: node_key.map(str::to_string),
            action_key: action_key.map(str::to_string),
            page_key: page_key.map(str::to_string),
            fix: fix.map(str::to_string),
        });
    }

    pub fn push_warning(
        &mut self,
        code: &str,
        message: impl Into<String>,
        node_key: Option<&str>,
        action_key: Option<&str>,
        page_key: Option<&str>,
        fix: Option<&str>,
    ) {
        self.warnings.push(LintIssue {
            code: code.into(),
            message: message.into(),
            node_key: node_key.map(str::to_string),
            action_key: action_key.map(str::to_string),
            page_key: page_key.map(str::to_string),
            fix: fix.map(str::to_string),
        });
    }
}

pub fn lint_menu(doc: &MenuDoc, registry: &RegistryView) -> LintReport {
    let mut report = LintReport::default();

    if doc.schema_version == 0 || doc.schema_version > super::MENU_SCHEMA_VERSION {
        report.push_error(
            "schema_version",
            "菜单版本不受支持，请升级后台后再编辑",
            None,
            None,
            None,
            None,
        );
    }

    let mut node_keys = BTreeSet::new();
    let mut page_primary_counts: BTreeMap<String, usize> = BTreeMap::new();

    for node in &doc.nodes {
        if !is_valid_short_key(&node.node_key) {
            report.push_error(
                "node_key_invalid",
                "按钮标识无效（需 1-12 位字母数字）",
                Some(&node.node_key),
                None,
                Some(&node.page_key),
                None,
            );
        }
        if !node_keys.insert(node.node_key.clone()) {
            report.push_error(
                "node_key_duplicate",
                format!("按钮标识重复：{}", node.node_key),
                Some(&node.node_key),
                None,
                Some(&node.page_key),
                None,
            );
        }
        if node.label.trim().is_empty() {
            report.push_error(
                "label_empty",
                "按钮还没有填写名称",
                Some(&node.node_key),
                None,
                Some(&node.page_key),
                None,
            );
        }
        let depth = doc.depth_of_node(&node.node_key);
        if depth == 0 || depth > MAX_MENU_DEPTH {
            report.push_error(
                "depth_exceeded",
                format!(
                    "菜单最多 {} 级，按钮「{}」已超过层级限制",
                    MAX_MENU_DEPTH,
                    node.display_label()
                ),
                Some(&node.node_key),
                None,
                Some(&node.page_key),
                None,
            );
        }
        if node.page_key != ROOT_PAGE_KEY && node_key_from_internal_page(&node.page_key).is_none() {
            report.push_error(
                "parent_page_invalid",
                "按钮挂载的位置不存在",
                Some(&node.node_key),
                None,
                Some(&node.page_key),
                None,
            );
        }
        if let Some(parent_key) = node_key_from_internal_page(&node.page_key) {
            if doc.find_node(parent_key).is_none() {
                report.push_error(
                    "orphan_node",
                    "按钮所属的上级按钮已不存在",
                    Some(&node.node_key),
                    None,
                    Some(&node.page_key),
                    None,
                );
            }
        }
        if node.rule.as_ref().is_some_and(|r| r.all.is_empty()) {
            report.push_warning(
                "rule_empty",
                "这个按钮的显示规则为空，会等同所有人可见",
                Some(&node.node_key),
                None,
                Some(&node.page_key),
                None,
            );
        }
        if node.button_style() == "primary" {
            *page_primary_counts.entry(node.page_key.clone()).or_default() += 1;
        }
    }

    for (page_key, count) in &page_primary_counts {
        if *count > 1 {
            report.push_error(
                "primary_exceeded",
                format!("同一页最多只能有一个主要按钮，当前有 {count} 个"),
                None,
                None,
                Some(page_key),
                None,
            );
        }
    }

    for node in &doc.nodes {
        let container = doc.has_children(&node.node_key);
        if container {
            if node.action_key.is_some() {
                report.push_error(
                    "container_has_action",
                    format!(
                        "按钮「{}」已经有内部页，不能再同时设置执行动作",
                        node.display_label()
                    ),
                    Some(&node.node_key),
                    node.action_key.as_deref(),
                    Some(&node.page_key),
                    Some("删除内部按钮，或清除它的执行动作"),
                );
            }
            if doc.children_of(&internal_page_key(&node.node_key)).is_empty() {
                report.push_warning(
                    "container_empty",
                    format!("按钮「{}」的内部页还没有按钮", node.display_label()),
                    Some(&node.node_key),
                    None,
                    Some(&node.page_key),
                    None,
                );
            }
            continue;
        }

        let Some(action_key) = node.action_key.as_deref() else {
            report.push_error(
                "leaf_without_action",
                format!("按钮「{}」还没有设置点了之后做什么", node.display_label()),
                Some(&node.node_key),
                None,
                Some(&node.page_key),
                Some("在右侧选择「点了之后」的具体目标"),
            );
            continue;
        };
        let Some(action) = doc.actions.get(action_key) else {
            report.push_error(
                "action_missing",
                format!("按钮「{}」引用的动作不存在", node.display_label()),
                Some(&node.node_key),
                Some(action_key),
                Some(&node.page_key),
                None,
            );
            continue;
        };
        validate_action(doc, registry, node, action, &mut report);
    }

    for page_key in doc.pages.keys() {
        if page_key == ROOT_PAGE_KEY {
            continue;
        }
        if registry.page_variables.contains_key(page_key) {
            continue;
        }
        let Some(owner) = node_key_from_internal_page(page_key) else {
            report.push_error(
                "page_key_invalid",
                format!("页面「{page_key}」不属于任何按钮"),
                None,
                None,
                Some(page_key),
                None,
            );
            continue;
        };
        if doc.find_node(owner).is_none() {
            report.push_error(
                "orphan_page",
                format!("页面「{page_key}」所属的按钮已不存在"),
                Some(owner),
                None,
                Some(page_key),
                None,
            );
        }
    }

    for page_key in doc.pages.keys() {
        if let Some(page) = doc.pages.get(page_key) {
            for block in &page.blocks {
                if !registry.blocks.is_empty() && !registry.has_block(&block.block_key) {
                    report.push_error(
                        "block_unknown",
                        format!("页面里的内容组件「{}」暂不支持", block.block_key),
                        None,
                        None,
                        Some(page_key),
                        None,
                    );
                }
            }
        }
    }

    let root_exit_nodes: Vec<_> = doc
        .children_of(ROOT_PAGE_KEY)
        .into_iter()
        .filter(|n| {
            doc.node_action(n)
                .map(|a| a.verb.is_system_nav())
                .unwrap_or(false)
        })
        .collect();
    if !root_exit_nodes.is_empty() {
        report.push_warning(
            "root_nav_redundant",
            format!(
                "根菜单放了 {} 个「返回」按钮，这是冗余的，但不影响使用",
                root_exit_nodes.len()
            ),
            Some(&root_exit_nodes[0].node_key),
            None,
            Some(ROOT_PAGE_KEY),
            None,
        );
    }

    for page_key in doc.pages.keys() {
        if page_key == ROOT_PAGE_KEY {
            continue;
        }
        let children = doc.children_of(page_key);
        if children.iter().any(|n| n.enabled)
            && !children.iter().any(|n| {
                n.enabled
                    && doc
                        .node_action(n)
                        .map(|a| a.verb.is_system_nav())
                        .unwrap_or(false)
            })
            && node_key_from_internal_page(page_key).and_then(|k| doc.find_node(k)).is_some()
        {
            report.push_warning(
                "page_missing_exit",
                "这个内部页还没有返回或返回首页按钮",
                node_key_from_internal_page(page_key),
                None,
                Some(page_key),
                Some("补一个「返回上一页」或「返回首页」"),
            );
        }
    }

    report
}

fn validate_action(
    doc: &MenuDoc,
    registry: &RegistryView,
    node: &super::doc::PlacementNode,
    action: &ActionRef,
    report: &mut LintReport,
) {
    if !is_valid_short_key(&action.key) {
        report.push_error(
            "action_key_invalid",
            "动作标识无效（需 1-12 位字母数字）",
            Some(&node.node_key),
            Some(&action.key),
            Some(&node.page_key),
            None,
        );
    }
    if action.key != action.key.trim() {
        report.push_error(
            "action_key_space",
            "动作标识不能包含空格",
            Some(&node.node_key),
            Some(&action.key),
            Some(&node.page_key),
            None,
        );
    }
    let callback_len = 2 + action.key.len();
    if callback_len > MAX_CALLBACK_BYTES {
        report.push_error(
            "callback_too_long",
            "按钮回调数据过长，请缩短按钮标识",
            Some(&node.node_key),
            Some(&action.key),
            Some(&node.page_key),
            None,
        );
    }

    let scope_theme = doc.inherited_scope_theme(&node.page_key);
    match action.verb {
        ActionVerb::NavBack | ActionVerb::NavHome => {}
        ActionVerb::OpenUrl | ActionVerb::OpenWebapp => {
            if action.target.trim().is_empty() {
                report.push_error(
                    "url_empty",
                    "还没有填写要打开的链接",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            } else if url::Url::parse(action.target.trim()).is_err() {
                report.push_error(
                    "url_invalid",
                    "链接格式不正确，应以 https:// 开头",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
        }
        ActionVerb::CopyText => {
            let len = action.target.chars().count();
            if len == 0 || len > 256 {
                report.push_error(
                    "copy_text_length",
                    "纯文本按钮内容需为 1-256 个字符",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
        }
        ActionVerb::Search => {
            let q = action
                .params
                .get("q")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if q.trim().is_empty() {
                report.push_error(
                    "search_empty",
                    "还没有填写要搜索的关键词",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
        }
        ActionVerb::DynamicVar => {
            let page_vars = doc
                .pages
                .get(&node.page_key)
                .map(|p| p.allowed_variables.as_slice())
                .unwrap_or(&[]);
            let allowed = registry.allowed_variables(&node.page_key, page_vars);
            if action.target.trim().is_empty() {
                report.push_error(
                    "dynamic_var_empty",
                    "还没有选择动态变量",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            } else if !allowed.iter().any(|v| v == &action.target) {
                report.push_error(
                    "dynamic_var_forbidden",
                    format!(
                        "这个页面不能使用动态变量「{}」，请换一个当前页面允许的变量",
                        action.target
                    ),
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
        }
        ActionVerb::PromptInput => {
            if action.target.trim().is_empty() && action.params.is_null() {
                report.push_error(
                    "prompt_empty",
                    "「先输入再执行」还没有设置输入类型",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
        }
        ActionVerb::Text => {
            if action.target.trim().is_empty() {
                report.push_error(
                    "text_empty",
                    "纯文本按钮还没有填写文字",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
        }
        ActionVerb::OpenPage | ActionVerb::Run => {
            let Some(module) = registry.module(&action.module_key) else {
                report.push_error(
                    "module_unknown",
                    format!("动作所属功能「{}」不存在", action.module_key),
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
                return;
            };
            let Some(target) = registry.target(&action.module_key, action.verb, &action.target)
            else {
                report.push_error(
                    "target_unknown",
                    format!(
                        "按钮「{}」选择的功能目标不存在，请重新选择",
                        node.display_label()
                    ),
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    Some("重新选择「点了之后」的具体目标"),
                );
                return;
            };
            if module.status == "planned" || target.status == "planned" {
                report.push_error(
                    "target_planned",
                    format!("「{}」暂未开放，不能发布", target.title),
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
            if action.verb == ActionVerb::OpenPage && action.target.trim().is_empty() {
                report.push_error(
                    "page_empty",
                    "还没有选择要打开的页面",
                    Some(&node.node_key),
                    Some(&action.key),
                    Some(&node.page_key),
                    None,
                );
            }
            if let Some(expected) = scope_theme.as_deref() {
                if module.theme != "system" && target.theme != "system" && target.theme != expected
                {
                    report.push_error(
                        "cross_theme_target",
                        format!(
                            "当前页面只允许「{expected}」主题的功能，不能选择「{}」",
                            target.title
                        ),
                        Some(&node.node_key),
                        Some(&action.key),
                        Some(&node.page_key),
                        None,
                    );
                }
            }
    }
        }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::action::ActionRef;
    use crate::menu::doc::{internal_page_key, MenuDoc, PageDoc, PlacementNode};
    use crate::menu::style::StyleValue;

    fn registry() -> RegistryView {
        RegistryView {
            modules: vec![
                ModuleView {
                    key: "discover".into(),
                    title: "发现".into(),
                    theme: "discover".into(),
                    status: "ready".into(),
                },
                ModuleView {
                    key: "me".into(),
                    title: "我的".into(),
                    theme: "me".into(),
                    status: "ready".into(),
                },
            ],
            targets: vec![
                TargetView {
                    module_key: "discover".into(), theme: "discover".into(),
                    verb: ActionVerb::OpenPage, target: "discover".into(),
                    title: "Discover".into(), status: "ready".into(), custom_target: false,
                },
                TargetView {
                    module_key: "me".into(), theme: "me".into(),
                    verb: ActionVerb::OpenPage, target: "me_overview".into(),
                    title: "Me".into(), status: "ready".into(), custom_target: false,
                },
            ],
            ..Default::default()
        }
    }

    fn action(key: &str, module: &str, page: &str) -> ActionRef {
        let mut a = ActionRef::open_page(key, module, page);
        a.target = page.into();
        a
    }

    #[test]
    fn valid_menu_passes() {
        let mut doc = MenuDoc::default();
        doc.ensure_page(ROOT_PAGE_KEY, "根菜单");
        let mut n = PlacementNode::new("n1", ROOT_PAGE_KEY, "发现");
        n.action_key = Some("x1".into());
        doc.nodes.push(n);
        doc.actions.insert("x1".into(), action("x1", "discover", "discover"));
        let report = lint_menu(&doc, &registry());
        assert!(report.ok(), "{:?}", report);
    }

    #[test]
    fn leaf_without_action_is_error() {
        let mut doc = MenuDoc::default();
        doc.ensure_page(ROOT_PAGE_KEY, "根菜单");
        doc.nodes.push(PlacementNode::new("n1", ROOT_PAGE_KEY, "空按钮"));
        let report = lint_menu(&doc, &registry());
        assert!(report.errors.iter().any(|e| e.code == "leaf_without_action"));
    }

    #[test]
    fn container_with_action_and_third_level_overflow_are_errors() {
        let mut doc = MenuDoc::default();
        doc.ensure_page(ROOT_PAGE_KEY, "根菜单");
        doc.ensure_page(&internal_page_key("n1"), "内部页");
        let mut n1 = PlacementNode::new("n1", ROOT_PAGE_KEY, "一级");
        n1.action_key = Some("x1".into());
        doc.nodes.push(n1);
        doc.actions.insert("x1".into(), action("x1", "discover", "discover"));

        let mut n2 = PlacementNode::new("n2", internal_page_key("n1"), "二级");
        n2.action_key = Some("x2".into());
        doc.nodes.push(n2);
        doc.actions.insert("x2".into(), action("x2", "discover", "discover"));

        doc.ensure_page(&internal_page_key("n2"), "三级页");
        let mut n3 = PlacementNode::new("n3", internal_page_key("n2"), "三级");
        n3.action_key = Some("x3".into());
        doc.nodes.push(n3);
        doc.actions.insert("x3".into(), action("x3", "discover", "discover"));

        doc.ensure_page(&internal_page_key("n3"), "四级页");
        let mut n4 = PlacementNode::new("n4", internal_page_key("n3"), "四级");
        n4.action_key = Some("x4".into());
        doc.nodes.push(n4);
        doc.actions.insert("x4".into(), action("x4", "discover", "discover"));

        let report = lint_menu(&doc, &registry());
        assert!(report.errors.iter().any(|e| e.code == "container_has_action"));
        assert!(report.errors.iter().any(|e| e.code == "depth_exceeded"));
    }

    #[test]
    fn cross_theme_and_dynamic_var_out_of_scope_are_errors() {
        let mut doc = MenuDoc::default();
        doc.ensure_page(ROOT_PAGE_KEY, "根菜单");
        let mut section = PageDoc::new(internal_page_key("n1"), "发现");
        section.scope_theme = Some("discover".into());
        doc.pages.insert(section.page_key.clone(), section);
        doc.nodes.push(PlacementNode::new("n1", ROOT_PAGE_KEY, "发现"));

        let mut bad = PlacementNode::new("n2", internal_page_key("n1"), "我的");
        bad.action_key = Some("x2".into());
        doc.nodes.push(bad);
        doc.actions.insert("x2".into(), action("x2", "me", "me_overview"));

        let mut var = PlacementNode::new("n3", internal_page_key("n1"), "变量");
        var.action_key = Some("x3".into());
        doc.nodes.push(var);
        let mut dyn_action = ActionRef::new("x3", "discover", ActionVerb::DynamicVar);
        dyn_action.target = "missing_var".into();
        doc.actions.insert("x3".into(), dyn_action);

        let report = lint_menu(&doc, &registry());
        assert!(report.errors.iter().any(|e| e.code == "cross_theme_target"));
        assert!(report.errors.iter().any(|e| e.code == "dynamic_var_forbidden"));
    }

    #[test]
    fn primary_more_than_once_is_error() {
        let mut doc = MenuDoc::default();
        doc.ensure_page(ROOT_PAGE_KEY, "根菜单");
        for (i, key) in ["n1", "n2"].iter().enumerate() {
            let mut n = PlacementNode::new(*key, ROOT_PAGE_KEY, format!("按钮{i}"));
            n.action_key = Some(format!("x{i}"));
            n.style
                .insert("button_style".into(), StyleValue::Text("primary".into()));
            doc.nodes.push(n);
            doc.actions
                .insert(format!("x{i}"), action(&format!("x{i}"), "discover", "discover"));
        }
        let report = lint_menu(&doc, &registry());
        assert!(report.errors.iter().any(|e| e.code == "primary_exceeded"));
    }
}
