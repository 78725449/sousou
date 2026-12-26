use serde_json::Value;
use sousou_core::action::{EntryTarget, EntrypointSpec, OrchestrationCatalog};
use sousou_core::ids::{
    ButtonId, PageId, is_valid_action_id, is_valid_button_id, is_valid_page_id,
};
use sousou_core::menu::contract::{
    ButtonBinding, ButtonDoc, MENU_CONTRACT_SCHEMA_VERSION, MenuDoc, PageDoc,
};
use std::collections::BTreeSet;

const CATALOG_JSON: &str = include_str!("../fixtures/stage0/orchestration-catalog.json");
const MENU_DOC_JSON: &str = include_str!("../fixtures/stage0/menu-doc.json");
const MATRIX_JSON: &str = include_str!("../fixtures/stage0/migration-matrix.json");

fn load_catalog() -> OrchestrationCatalog {
    serde_json::from_str(CATALOG_JSON).expect("catalog fixture must parse")
}

fn load_doc() -> MenuDoc {
    serde_json::from_str(MENU_DOC_JSON).expect("menu doc fixture must parse")
}

#[test]
fn frozen_catalog_and_menu_doc_fixture_validate() {
    let catalog = load_catalog();
    let catalog_issues = catalog.validate();
    assert!(
        catalog_issues.is_empty(),
        "catalog fixture issues: {catalog_issues:?}"
    );
    let doc = load_doc();
    let issues = doc.validate(&catalog);
    assert!(issues.is_empty(), "menu doc fixture issues: {issues:?}");
    assert_eq!(doc.schema_version, MENU_CONTRACT_SCHEMA_VERSION);

    let roundtrip_catalog: OrchestrationCatalog =
        serde_json::from_str(&serde_json::to_string(&catalog).unwrap()).unwrap();
    assert_eq!(roundtrip_catalog, catalog);
    let roundtrip_doc: MenuDoc =
        serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(roundtrip_doc, doc);

    // Every multi-item template must identify its item-label field so the
    // generic renderer never guesses domain-specific field names.
    for variable in &catalog.variables {
        for template in &variable.templates {
            if template.layout.max_items != Some(1) {
                assert!(
                    template.label_field.is_some(),
                    "multi-item template {}.{} must declare label_field",
                    variable.key,
                    template.key
                );
            }
        }
    }
    let category = catalog.variable("分类").unwrap();
    assert_eq!(category.templates[0].label_field.as_deref(), Some("title"));
    let keywords = catalog.variable("热搜词列表").unwrap();
    assert_eq!(keywords.templates[0].label_field.as_deref(), Some("keyword"));

    // A variable button may only exist on a page where that variable has been
    // inserted; this keeps data availability and button ownership aligned.
    for button in &doc.buttons {
        if let ButtonBinding::Variable { variable_key, .. } = &button.binding {
            let page = doc.pages.get(&button.page_id).unwrap();
            assert!(
                page.inserted_variables.iter().any(|key| key == variable_key),
                "{} references {} not inserted on {}",
                button.id,
                variable_key,
                button.page_id
            );
        }
    }
}

#[test]
fn variable_button_requires_variable_inserted_on_owning_page() {
    let catalog = load_catalog();
    let mut doc = load_doc();
    let page = doc.pages.get_mut(&PageId::new("page:hot")).unwrap();
    page.inserted_variables.retain(|key| key != "热搜词列表");
    let codes: Vec<_> = doc.validate(&catalog).into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"variable_button_variable_not_inserted".to_string()));
}

#[test]
fn fixture_covers_every_button_binding_shape() {
    let doc = load_doc();
    let mut kinds = std::collections::BTreeSet::new();
    for button in &doc.buttons {
        let k = match &button.binding {
            ButtonBinding::Unbound => "unbound",
            ButtonBinding::Page { .. } => "page",
            ButtonBinding::Action { .. } => "action",
            ButtonBinding::Url { .. } => "url",
            ButtonBinding::Variable { .. } => "variable",
        };
        kinds.insert(k);
    }
    assert_eq!(
        kinds.into_iter().collect::<Vec<_>>(),
        vec!["action", "page", "url", "variable"]
    );
}

#[test]
fn menu_contract_rejects_self_reference_unknown_fields_and_old_schema() {
    let catalog = load_catalog();
    let mut doc = load_doc();
    let self_button = doc
        .buttons
        .iter()
        .find(|b| matches!(b.binding, ButtonBinding::Page { .. }))
        .cloned()
        .unwrap();
    let page_id = self_button.page_id.clone();
    doc.buttons.push(ButtonDoc::new(
        ButtonId::new("btn:stage0-self"),
        page_id.clone(),
        "自指",
        ButtonBinding::Page {
            page_id: page_id.clone(),
        },
    ));
    let codes: Vec<_> = doc.validate(&catalog).into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"self_referencing_page_button".to_string()));

    let old_source: Result<PageDoc, _> =
        serde_json::from_str(r#"{"title":"A","source":"page_entry"}"#);
    assert!(old_source.is_err());

    let old_schema: MenuDoc = serde_json::from_str(
        &MENU_DOC_JSON.replace("\"schema_version\": 5", "\"schema_version\": 4"),
    )
    .unwrap();
    let codes: Vec<_> = old_schema
        .validate(&catalog)
        .into_iter()
        .map(|v| v.code)
        .collect();
    assert!(codes.contains(&"unsupported_menu_schema_version".to_string()));
}

#[test]
fn legacy_derived_page_id_is_not_valid_in_new_contract() {
    let catalog = load_catalog();
    let mut doc = MenuDoc::default();
    doc.pages
        .insert(PageId::new("p:n123"), PageDoc::new("旧页"));
    let codes: Vec<_> = doc.validate(&catalog).into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"invalid_page_id".to_string()));
}
#[test]
fn migration_matrix_is_complete_and_contract_compatible() {
    let matrix: Value = serde_json::from_str(MATRIX_JSON).expect("matrix must parse");
    let counts = &matrix["counts"];
    assert_eq!(counts["old_pages"], 130);
    assert_eq!(counts["old_nodes"], 385);
    assert_eq!(counts["old_actions"], 236);
    assert_eq!(counts["old_commands"], 43);
    assert_eq!(counts["mapped_pages"], 130);
    assert_eq!(counts["mapped_commands"], 43);
    assert_eq!(counts["mapped_nodes"], 385);
    assert_eq!(counts["mapped_actions"], 236);
    assert_eq!(counts["unmapped"], 0);
    assert!(matrix["unmapped"].as_array().unwrap().is_empty());

    let page_rows = matrix["pages"].as_array().unwrap();
    assert_eq!(page_rows.len(), 130);
    let mut page_ids = BTreeSet::new();
    for row in page_rows {
        let id = row["new_page_id"].as_str().unwrap();
        assert!(is_valid_page_id(id), "invalid mapped page id {id}");
        assert!(
            page_ids.insert(id.to_string()),
            "duplicate mapped page id {id}"
        );
    }

    let mut button_ids = BTreeSet::new();
    let node_rows = matrix["nodes"].as_array().unwrap();
    assert_eq!(node_rows.len(), 385);
    for row in node_rows {
        let button_id = row["new_button_id"].as_str().unwrap();
        assert!(
            is_valid_button_id(button_id),
            "invalid mapped button id {button_id}"
        );
        assert!(
            button_ids.insert(button_id.to_string()),
            "duplicate button id {button_id}"
        );
        let page_id = row["new_page_id"].as_str().unwrap();
        assert!(page_ids.contains(page_id), "button page missing: {page_id}");
        let binding: ButtonBinding = serde_json::from_value(row["new_binding"].clone())
            .expect("matrix new_binding must match frozen ButtonBinding");
        let expected_prefix = match binding {
            ButtonBinding::Page { ref page_id } => {
                assert!(
                    page_ids.contains(page_id.as_str()),
                    "page target missing {page_id}"
                );
                "页面·"
            }
            ButtonBinding::Action { ref action_id } => {
                assert!(
                    is_valid_action_id(action_id.as_str()),
                    "bad action id {action_id}"
                );
                "动作·"
            }
            ButtonBinding::Variable {
                ref variable_key,
                ref template_key,
            } => {
                assert!(!variable_key.is_empty() && !template_key.is_empty());
                "变量·"
            }
            ButtonBinding::Url { ref url } => {
                assert!(!url.is_empty());
                "链接·"
            }
            ButtonBinding::Unbound => "按钮·",
        };
        if let ButtonBinding::Page { page_id: target } = &binding {
            assert_ne!(
                target.as_str(),
                page_id,
                "self reference survived migration: {button_id}"
            );
        }
        assert_eq!(row["new_tree_prefix"].as_str().unwrap(), expected_prefix);
    }

    let action_rows = matrix["actions"].as_array().unwrap();
    assert_eq!(action_rows.len(), 236);
    for row in action_rows {
        assert_eq!(row["status"], "mapped");
        let _: ButtonBinding = serde_json::from_value(row["new_binding"].clone())
            .expect("old action row must carry a contract binding");
        assert!(!row["new_target"].as_str().unwrap().is_empty());
    }

    let commands = matrix["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 43);
    for row in commands {
        if row["status"] == "retired" {
            assert!(row["new_entrypoint"].is_null());
            continue;
        }
        let ep: EntrypointSpec = serde_json::from_value(row["new_entrypoint"].clone())
            .expect("matrix entrypoint must match frozen EntrypointSpec");
        // Legacy channel action rows stay in the historical matrix, but the live
        // Stage 9 contract rejects Channel + Action entrypoints at validation time.
        let issues: Vec<_> = ep.validate().into_iter()
            .filter(|v| v.code != "channel_action_unsupported")
            .collect();
        assert!(issues.is_empty(), "entrypoint issue for {:?}: {:?}", ep.command, issues);
        if let EntryTarget::Page { page_id } = &ep.target {
            assert!(is_valid_page_id(page_id.as_str()));
        }
        if let EntryTarget::Action { action_id } = &ep.target {
            assert!(is_valid_action_id(action_id.as_str()));
        }
    }
    let deduped = matrix["deduped_entrypoints"].as_array().unwrap();
    assert_eq!(deduped.len(), 41);
    let mut command_keys = BTreeSet::new();
    for value in deduped {
        let ep: EntrypointSpec = serde_json::from_value(value.clone()).unwrap();
        let issues: Vec<_> = ep.validate().into_iter()
            .filter(|v| v.code != "channel_action_unsupported")
            .collect();
        assert!(issues.is_empty(), "deduped entrypoint issues: {:?}", issues);
        assert!(
            command_keys.insert(ep.uniqueness_key()),
            "duplicate deduped command {:?}",
            ep.command
        );
    }

    let templates = matrix["variable_templates"].as_array().unwrap();
    assert!(!templates.is_empty());
    for row in templates {
        assert_eq!(row["status"], "mapped");
        assert!(is_valid_action_id(row["producer_action"].as_str().unwrap()));
        let target = &row["new_target"];
        match target["kind"].as_str().unwrap() {
            "action" => assert!(is_valid_action_id(target["action_id"].as_str().unwrap())),
            "url" | "page" => {}
            other => panic!("unexpected template target kind {other}"),
        }
    }
    let page_variables = matrix["page_variables"].as_array().unwrap();
    assert_eq!(page_variables.len(), 61);
    for row in page_variables {
        assert_eq!(row["status"], "mapped");
        assert!(is_valid_action_id(row["producer_action"].as_str().unwrap()));
    }
}
