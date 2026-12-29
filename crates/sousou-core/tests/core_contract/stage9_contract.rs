use sousou_core::action::{
    ActionBindingMode, ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract,
    ActionOutputField, ActionOutputKind, CommandKind, EntryScope, EntryTarget, EntrypointSpec,
    OrchestrationCatalog, ValueKind, VariableDef,
};
use sousou_core::ids::{ActionId, ButtonId, PageId};
use sousou_core::menu::contract::{ButtonBinding, ButtonDoc, MenuDoc, PageDoc};

fn data_action(id: &str, mode: ActionBindingMode) -> ActionDef {
    ActionDef {
        id: ActionId::new(id),
        title: "数据查询".into(),
        description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract {
            kind: ActionOutputKind::Data,
            fields: vec![ActionOutputField {
                key: "title".into(),
                label: "标题".into(),
                kind: ValueKind::Text,
            }],
        },
        effect: ActionEffect::Read,
        binding_mode: mode,
    }
}

fn entry(command: &str, scope: EntryScope, target: EntryTarget) -> EntrypointSpec {
    EntrypointSpec {
        command: command.into(),
        title: command.into(),
        scope,
        kind: CommandKind::Utility,
        admin_only: false,
        published: true,
        order: 0,
        aliases: Vec::new(),
        target,
    }
}

#[test]
fn producer_binding_requires_data_output() {
    let mut def = data_action("query.rows", ActionBindingMode::Producer);
    def.output = ActionOutputContract::default();
    let codes: Vec<String> = def.validate().into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"producer_requires_data_output".to_string()), "{codes:?}");
}

#[test]
fn menu_action_button_rejects_non_direct_binding() {
    let mut doc = MenuDoc::default();
    let page = PageId::new("cmd:bot:start");
    doc.pages.insert(page.clone(), PageDoc::new("开始"));
    doc.buttons.push(ButtonDoc::new(
        ButtonId::new("btn:bad"),
        page,
        "错误绑定",
        ButtonBinding::Action { action_id: ActionId::new("query.rows") },
    ));
    let catalog = OrchestrationCatalog {
        actions: vec![
            data_action("query.rows", ActionBindingMode::Template),
            data_action("query.ok", ActionBindingMode::Direct),
        ],
        entrypoints: vec![],
        variables: vec![],
    };
    let codes: Vec<String> = doc.validate(&catalog).into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"button_action_not_direct".to_string()), "{codes:?}");
}

#[test]
fn variable_pagination_defaults_to_false_and_roundtrips_true() {
    let without = serde_json::json!({
        "key": "榜单",
        "title": "榜单",
        "producer_action": "query.rows"
    });
    let var: VariableDef = serde_json::from_value(without).unwrap();
    assert!(!var.pagination);

    let with = serde_json::json!({
        "key": "榜单",
        "title": "榜单",
        "producer_action": "query.rows",
        "pagination": true,
        "producer_inputs": { "page": 1 }
    });
    let var: VariableDef = serde_json::from_value(with).unwrap();
    assert!(var.pagination);
    assert_eq!(var.producer_inputs.get("page").and_then(|v| v.as_i64()), Some(1));
    let round: VariableDef = serde_json::from_str(&serde_json::to_string(&var).unwrap()).unwrap();
    assert_eq!(round, var);
}

#[test]
fn entrypoint_aliases_are_unique_routes_and_channel_action_is_rejected() {
    let mut catalog = OrchestrationCatalog {
        actions: vec![data_action("query.rows", ActionBindingMode::Internal)],
        entrypoints: vec![
            entry("search", EntryScope::Group, EntryTarget::Action { action_id: ActionId::new("query.rows") }),
            entry("helper", EntryScope::Group, EntryTarget::Action { action_id: ActionId::new("hot.keywords.query") }),
        ],
        variables: vec![],
    };
    catalog.entrypoints[0].aliases = vec!["so".into()];
    catalog.entrypoints[1].aliases = vec!["so".into()];
    let codes: Vec<String> = catalog.validate().into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"duplicate_entrypoint_route".to_string()), "{codes:?}");

    let channel = OrchestrationCatalog {
        actions: vec![data_action("query.rows", ActionBindingMode::Internal)],
        entrypoints: vec![entry(
            "action_cmd",
            EntryScope::Channel,
            EntryTarget::Action { action_id: ActionId::new("query.rows") },
        )],
        variables: vec![],
    };
    let codes: Vec<String> = channel.validate().into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"channel_action_unsupported".to_string()), "{codes:?}");

}