//! Feature modules: each domain registers atomic actions here.
//!
//! Feature code owns action definitions, handlers, input handlers and variable
//! projections for one business domain. The menu engine only references ids.

pub mod ads;
pub mod assets;
pub mod clone;
pub mod discover;
pub mod earn;
pub mod growth;
pub mod group;
pub mod help;
pub mod hot;
pub mod ranking;
pub mod report;
pub mod search;
pub mod submission;
pub mod system;
pub mod wallet;

#[cfg(test)]
pub(crate) mod test_support;

use crate::actions::ActionRegistry;
use sousou_core::action::{EntrypointSpec, OrchestrationCatalog, VariableDef};

/// Startup registration entry. Unknown/duplicate action ids fail loudly in
/// `ActionRegistry::register`; no feature may register a second dispatcher.
pub fn register_all(registry: &mut ActionRegistry) {
    system::register(registry);
    wallet::register(registry);
    earn::register(registry);
    growth::register(registry);
    group::register(registry);
    clone::register(registry);
    ads::register(registry);
    report::register(registry);
    submission::register(registry);
    hot::register(registry);
    assets::register(registry);
    discover::register(registry);
    ranking::register(registry);
    search::register(registry);
    help::register(registry);
}

/// Project the registered handlers and feature declarations into the frozen
/// action/entrypoint/variable catalog consumed by the menu editor.
pub fn catalog(registry: &ActionRegistry) -> OrchestrationCatalog {
    OrchestrationCatalog {
        actions: registry.defs(),
        entrypoints: entrypoints(),
        variables: variables(),
    }
}

pub fn variables() -> Vec<VariableDef> {
    let mut out = Vec::new();
    out.extend(wallet::variables());
    out.extend(earn::variable_defs());
    out.extend(ads::variable_defs());
    out.extend(hot::variable_defs());
    out.extend(discover::variable_defs());
    out.extend(assets::variable_defs());
    out.extend(ranking::variable_defs());
    out
}

pub fn entrypoints() -> Vec<EntrypointSpec> {
    crate::commands::entrypoints()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frozen_catalog_action_definition_is_registered_without_drift() {
        let catalog: OrchestrationCatalog = serde_json::from_str(include_str!(
            "../../../sousou-core/tests/fixtures/stage0/orchestration-catalog.json"
        ))
        .expect("stage0 catalog fixture");
        let registry = crate::actions::build_registry();
        let missing: Vec<_> = catalog
            .actions
            .iter()
            .filter(|a| !registry.contains(a.id.as_str()))
            .map(|a| a.id.to_string())
            .collect();
        assert!(missing.is_empty(), "unregistered frozen actions: {missing:?}");
        for def in &catalog.actions {
            let actual = &registry.get(def.id.as_str()).unwrap().def;
            assert_eq!(actual, def, "action definition drift for {}", def.id);
        }
    }

    #[test]
    fn every_frozen_catalog_variable_is_projected_without_drift() {
        let fixture: OrchestrationCatalog = serde_json::from_str(include_str!(
            "../../../sousou-core/tests/fixtures/stage0/orchestration-catalog.json"
        ))
        .expect("stage0 catalog fixture");
        let registry = crate::actions::build_registry();
        let runtime = catalog(&registry);
        let missing: Vec<_> = fixture
            .variables
            .iter()
            .filter(|v| !runtime.variables.iter().any(|x| x.key == v.key))
            .map(|v| v.key.clone())
            .collect();
        assert!(missing.is_empty(), "missing projected variables: {missing:?}");
        for expected in &fixture.variables {
            let actual = runtime.variables.iter().find(|v| v.key == expected.key).unwrap();
            assert_eq!(actual, expected, "variable definition drift for {}", expected.key);
        }
    }

    #[test]
    fn every_frozen_entrypoint_is_registered_without_drift() {
        let fixture: OrchestrationCatalog = serde_json::from_str(include_str!(
            "../../../sousou-core/tests/fixtures/stage0/orchestration-catalog.json"
        ))
        .expect("stage0 catalog fixture");
        let actual = crate::commands::all();
        for expected in &fixture.entrypoints {
            let found = actual.iter().find(|c| {
                c.spec.command == expected.command
                    && format!("{:?}", c.spec.scope).to_lowercase() == format!("{:?}", expected.scope).to_lowercase()
                    && c.spec.admin_only == expected.admin_only
            });
            let found = found.unwrap_or_else(|| panic!("missing entrypoint {:?}", expected));
            assert_eq!(found.spec, *expected, "entrypoint drift for {}", expected.command);
        }
    }

    #[test]
    fn runtime_catalog_validates_against_registered_actions() {
        let registry = crate::actions::build_registry();
        let catalog = catalog(&registry);
        assert!(catalog.variables.iter().any(|v| v.key == "充值金额"));
        assert!(catalog.entrypoints.iter().any(|e| e.command == "recharge"));
        let issues = catalog.validate();
        assert!(issues.is_empty(), "catalog issues: {issues:?}");
    }
}
