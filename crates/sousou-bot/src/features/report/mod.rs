//! Report domain: `/report` content reports.

pub mod actions;

use crate::actions::ActionRegistry;

pub fn register(registry: &mut ActionRegistry) {
    actions::register(registry);
}


pub fn entrypoints() -> Vec<sousou_core::action::EntrypointSpec> {
    vec![sousou_core::action::EntrypointSpec {
        command: "report".into(),
        title: "举报".into(),
        scope: sousou_core::action::EntryScope::Bot,
        kind: sousou_core::action::CommandKind::Flow,
        admin_only: false,
        published: true,
        order: 110,
        aliases: Vec::new(),
        target: sousou_core::action::EntryTarget::Action {
            action_id: sousou_core::ids::ActionId::new(actions::REPORT_CREATE_ID),
        },
    }]
}
