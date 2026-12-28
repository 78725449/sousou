use std::path::Path;
use sousou_core::action::OrchestrationCatalog;
use sousou_core::menu::contract::MenuDoc;

#[test]
fn migrated_manual_menu_snapshot_validates_against_frozen_catalog() {
    let doc: MenuDoc = serde_json::from_str(include_str!("../fixtures/stage5/manual-menu-v5.json"))
        .expect("stage5 menu snapshot must deserialize");
    let catalog: OrchestrationCatalog =
        serde_json::from_str(include_str!("../fixtures/stage0/orchestration-catalog.json"))
            .expect("stage0 catalog fixture");
    let issues = doc.validate(&catalog);
    assert!(issues.is_empty(), "menu snapshot validation issues: {issues:?}");
    assert_eq!(doc.pages.len(), 138);
    assert_eq!(doc.buttons.len(), 387);
    assert_eq!(catalog.actions.len(), 53);
    assert_eq!(catalog.entrypoints.len(), 26);
    assert_eq!(catalog.variables.len(), 19);
}

#[test]
fn retired_menu_and_action_shell_symbols_are_absent() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent().unwrap()
        .parent().unwrap();
    let crates = workspace.join("crates");
    let forbidden = [
        "button_registry",
        "ButtonSource",
        "ActionVerb",
        "PromptSpec",
        "InputKind",
        "PromptInput",
        "CapabilityModule",
        "CapabilityManifest",
        "menu_data::",
        "dispatch::dispatch_action",
        "internalPageKey",
        "node.source",
        "inferSourceFromAction",
        "actionForRegistryItem",
        "registryItemsByCategory",
        "menu::modules",
        "menu::registry",
        "menu::doc_render",
        "menu::router",
        "menu::surface_bot",
        "ActionRequest",
        "legacy_actions",
        "resolve_action_alias",
        "resolve_ads_keyword_alias",
        "nav.start",
        "fn menu_callback",
        "fn action_callback",
        "group_action",
        "hot.window.",
        "ranking.board.",
        "discover.category_keywords.query",
        "\"m:",
        "\"g:",
        "\"s|",
        "\"r:",
        "InputSource::PageContext",
        "VariableInputBinding::PageContext",
        "body_vars.dynamic",
        "SYSTEM_VARS",
        "CAPABILITY_KEY",
        "renderButtonStripOnly",
        "showContextMenu",
        "handle_group_admin_command",
        "parse_group_search_command",
    ];
    let mut hits = Vec::new();
    for crate_dir in std::fs::read_dir(&crates).unwrap().flatten() {
        let src = crate_dir.path().join("src");
        if !src.is_dir() { continue; }
        collect_hits(&src, &forbidden, &mut hits);
    }
    assert!(hits.is_empty(), "retired shell symbols found: {hits:?}");
}

/// 安全词表 / 安全门禁只能有**一份实现**（2026-12-28，唯一实现）：
/// 词表与 `SafetySentinel` 在 `crates/sousou-core/src/safety.rs`；其它 crate 只许 `use`，
/// 不许再定义同名结构体 / 函数（曾是「algo 一份实现 + core 一份手写副本」两处分叉）。
#[test]
fn safety_wordlists_and_sentinel_have_a_single_implementation() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent().unwrap()
        .parent().unwrap();
    let crates = workspace.join("crates");
    // 只能出现在 core/src/safety.rs 的定义性声明（其它文件出现这些 `pub struct/fn/const` 定义即分叉）。
    let single_defs = [
        "pub struct KeywordSets",
        "pub struct SafetySentinel",
        "pub fn explicit_minor_age",
        "pub fn infer_nsfw_content",
        "pub fn is_safe_keyword",
        "pub const CATEGORIES: &[CategoryInfo]",
    ];
    let canonical = workspace.join("crates").join("sousou-core").join("src").join("safety.rs");
    let canonical_text = std::fs::read_to_string(&canonical).expect("core safety.rs must exist");
    for needle in single_defs {
        assert!(canonical_text.contains(needle), "core safety.rs 缺定义：{needle}");
    }
    let mut hits = Vec::new();
    for crate_dir in std::fs::read_dir(&crates).unwrap().flatten() {
        let src = crate_dir.path().join("src");
        if !src.is_dir() { continue; }
        for entry in walk_rs(&src) {
            if entry == canonical { continue; }
            let text = std::fs::read_to_string(&entry).unwrap_or_default();
            for needle in single_defs {
                if text.contains(needle) {
                    hits.push(format!("{} 定义了 {needle}（应只在 core safety.rs）", entry.display()));
                }
            }
        }
    }
    assert!(hits.is_empty(), "安全实现出现第二份定义：{hits:?}");
}

fn walk_rs(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            out.extend(walk_rs(&p));
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
    out
}

fn collect_hits(dir: &Path, forbidden: &[&str], hits: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_hits(&path, forbidden, hits);
        } else if matches!(path.extension().and_then(|s| s.to_str()), Some("rs" | "js" | "css")) {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            for term in forbidden {
                if text.contains(term) {
                    hits.push(format!("{} contains {term}", path.display()));
                }
            }
        }
    }
}
