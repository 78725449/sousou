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

/// 每个 feature 模块对外暴露变量声明的唯一入口（`variables()` / `variable_defs()` 二选一）。
/// `variables()` 直接由这张表驱动，所以不存在「表里登记了却忘了 extend」的漂移；
/// 测试 `every_feature_declaring_variables_is_listed_in_the_projection_table` 负责保证
/// 新增 feature 声明了变量就必须在这里登记。
const FEATURE_VARIABLE_PROJECTIONS: &[(&str, fn() -> Vec<VariableDef>)] = &[
    ("wallet", wallet::variables),
    ("earn", earn::variable_defs),
    ("ads", ads::variable_defs),
    ("hot", hot::variable_defs),
    ("discover", discover::variable_defs),
    ("assets", assets::variable_defs),
    ("ranking", ranking::variable_defs),
];

pub fn variables() -> Vec<VariableDef> {
    let mut out = Vec::new();
    for (_module, projection) in FEATURE_VARIABLE_PROJECTIONS {
        out.extend(projection());
    }
    out
}

pub fn entrypoints() -> Vec<EntrypointSpec> {
    crate::commands::entrypoints()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `variables()` 的聚合结果必须是各 feature 声明变量的并集：每个登记模块至少贡献
    /// 一个 VariableDef，且 key 不重复、不出现空 key。
    #[test]
    fn variables_aggregate_every_feature_projection_without_gaps() {
        let mut keys: Vec<String> = Vec::new();
        for (module, projection) in FEATURE_VARIABLE_PROJECTIONS {
            let defs = projection();
            assert!(
                !defs.is_empty(),
                "feature `{module}` is listed in FEATURE_VARIABLE_PROJECTIONS but yields no VariableDef"
            );
            keys.extend(defs.into_iter().map(|d| d.key));
        }
        let actual: Vec<String> = variables().into_iter().map(|d| d.key).collect();
        let mut expected_sorted = keys.clone();
        expected_sorted.sort();
        let mut actual_sorted = actual.clone();
        actual_sorted.sort();
        assert_eq!(
            actual_sorted, expected_sorted,
            "features::variables() drift vs per-feature projections"
        );
        let mut unique = actual.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), actual.len(), "duplicate variable keys in features::variables()");
        assert!(actual.iter().all(|k| !k.trim().is_empty()), "empty variable key in features::variables()");
    }

    /// 源码扫描：任何在 `features/<module>` 里声明了 `pub fn variable_defs(` /
    /// `pub fn variables(` 的模块都必须在 `variables()`（即 FEATURE_VARIABLE_PROJECTIONS）里登记。
    /// 这挡住了「加了新 feature 变量却没登记，菜单编辑器看不到」的风险。
    #[test]
    fn every_feature_declaring_variables_is_listed_in_the_projection_table() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("features");
        let mut declaring: Vec<String> = Vec::new();
        for entry in std::fs::read_dir(&root).expect("features dir").flatten() {
            let path = entry.path();
            let (module, source) = if path.is_dir() {
                let name = path.file_name().unwrap().to_string_lossy().to_string();
                (name, path.join("mod.rs"))
            } else {
                let name = path.file_stem().unwrap().to_string_lossy().to_string();
                (name, path.clone())
            };
            if module == "mod" || module == "test_support" {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&source) else { continue };
            let declares =
                text.contains("pub fn variable_defs(") || text.contains("pub fn variables(");
            if declares {
                declaring.push(module);
            }
        }
        assert!(!declaring.is_empty(), "scanner found no feature module declaring variables");
        let registered: Vec<String> =
            FEATURE_VARIABLE_PROJECTIONS.iter().map(|(m, _)| (*m).to_string()).collect();
        let missing: Vec<&String> =
            declaring.iter().filter(|m| !registered.contains(*m)).collect();
        assert!(
            missing.is_empty(),
            "feature modules declare variables but are absent from features::variables(): {missing:?}"
        );
        let extra: Vec<&String> = registered
            .iter()
            .filter(|m| !declaring.iter().any(|d| d == *m))
            .collect();
        assert!(
            extra.is_empty(),
            "FEATURE_VARIABLE_PROJECTIONS lists modules that declare no variables: {extra:?}"
        );
    }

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
