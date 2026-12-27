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
