use sousou_core::action::{
    ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract, ActionOutputField,
    ActionOutputKind, CommandKind, EntryScope, EntryTarget, EntrypointSpec, OrchestrationCatalog,
    ValueKind,
};
use sousou_core::ids::ActionId;

fn data_action(id: &str) -> ActionDef {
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
fn entrypoint_aliases_are_unique_routes_and_channel_action_is_rejected() {
    let mut catalog = OrchestrationCatalog {
        actions: vec![data_action("query.rows")],
        entrypoints: vec![
            entry("search", EntryScope::Group, EntryTarget::Action { action_id: ActionId::new("query.rows") }),
            entry("helper", EntryScope::Group, EntryTarget::Action { action_id: ActionId::new("hot.keywords.query") }),
        ],
    };
    catalog.entrypoints[0].aliases = vec!["so".into()];
    catalog.entrypoints[1].aliases = vec!["so".into()];
    let codes: Vec<String> = catalog.validate().into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"duplicate_entrypoint_route".to_string()), "{codes:?}");

    let channel = OrchestrationCatalog {
        actions: vec![data_action("query.rows")],
        entrypoints: vec![entry(
            "action_cmd",
            EntryScope::Channel,
            EntryTarget::Action { action_id: ActionId::new("query.rows") },
        )],
    };
    let codes: Vec<String> = channel.validate().into_iter().map(|v| v.code).collect();
    assert!(codes.contains(&"channel_action_unsupported".to_string()), "{codes:?}");

}