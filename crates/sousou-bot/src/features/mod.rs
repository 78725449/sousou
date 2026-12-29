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

/// 能力插件表：**唯一**的登记表（声明 / 注册 / 变量投影都从这里驱动）。
///
/// 加一个新能力 = 在 `features/<域>/` 建目录 + 在本表加一行
/// （守卫 `every_feature_module_is_registered_in_register_all` 会检查目录是否在册）。
///
/// - `register`：把自己的 `ActionDef` 注册进 `ActionRegistry`
/// - `variables`：可选，声明本能力的动态变量（`None` = 不声明）
pub struct Capability {
    pub id: &'static str,
    pub register: fn(&mut ActionRegistry),
    pub variables: Option<fn() -> Vec<VariableDef>>,
}

/// 全部能力（顺序 = 菜单里的展示顺序）。
pub const CAPABILITIES: &[Capability] = &[
    Capability { id: "system", register: system::register, variables: None },
    Capability { id: "wallet", register: wallet::register, variables: Some(wallet::variables) },
    Capability { id: "earn", register: earn::register, variables: Some(earn::variable_defs) },
    Capability { id: "growth", register: growth::register, variables: None },
    Capability { id: "group", register: group::register, variables: None },
    Capability { id: "clone", register: clone::register, variables: None },
    Capability { id: "ads", register: ads::register, variables: Some(ads::variable_defs) },
    Capability { id: "report", register: report::register, variables: None },
    Capability { id: "submission", register: submission::register, variables: None },
    Capability { id: "hot", register: hot::register, variables: Some(hot::variable_defs) },
    Capability { id: "assets", register: assets::register, variables: Some(assets::variable_defs) },
    Capability { id: "discover", register: discover::register, variables: Some(discover::variable_defs) },
    Capability { id: "ranking", register: ranking::register, variables: Some(ranking::variable_defs) },
    Capability { id: "search", register: search::register, variables: None },
];

/// Startup registration entry. Unknown/duplicate action ids fail loudly in
/// `ActionRegistry::register`; no feature may register a second dispatcher.
pub fn register_all(registry: &mut ActionRegistry) {
    for cap in CAPABILITIES {
        (cap.register)(registry);
    }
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

/// 变量投影：由 `CAPABILITIES` 表驱动（表里登记了就会投影，不再有第二张表）。
pub fn variables() -> Vec<VariableDef> {
    let mut out = Vec::new();
    for cap in CAPABILITIES {
        if let Some(projection) = cap.variables {
            out.extend(projection());
        }
    }
    out
}

/// 旧「命令入口表」已删（§11 步骤 6：命令表在 `commands::registry`）。
///
/// `OrchestrationCatalog.entrypoints` 是旧菜单编辑器的形状（`EntryTarget::Page`）；
/// 它随步骤 8「后台换编辑器」一起退役，这里先返回空表避免再造旧形状。
pub fn entrypoints() -> Vec<EntrypointSpec> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `variables()` 的聚合结果必须是各 feature 声明变量的并集：每个登记模块至少贡献
    /// 一个 VariableDef，且 key 不重复、不出现空 key。
    #[test]
    fn variables_aggregate_every_feature_projection_without_gaps() {
        let mut keys: Vec<String> = Vec::new();
        for cap in CAPABILITIES {
            let Some(projection) = cap.variables else { continue };
            let defs = projection();
            assert!(
                !defs.is_empty(),
                "capability `{}` is listed in CAPABILITIES but yields no VariableDef", cap.id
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
            CAPABILITIES.iter().filter(|c| c.variables.is_some()).map(|c| c.id.to_string()).collect();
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
            "CAPABILITIES 里登记了 variables 但该模块并不声明变量: {extra:?}"
        );
    }

    /// 冻结 fixture 里的 `entrypoints` 是旧形状（`EntryTarget::Page` 已删，§11 步骤 6），
    /// 所以只解析 `actions` 一段做 drift 校验。
    fn frozen_fixture_section(section: &str) -> serde_json::Value {
        let raw: serde_json::Value = serde_json::from_str(include_str!(
            "../../../sousou-core/tests/fixtures/stage0/orchestration-catalog.json"
        ))
        .expect("stage0 catalog fixture");
        raw.get(section).cloned().unwrap_or(serde_json::Value::Null)
    }

    #[test]
    fn every_frozen_catalog_action_definition_is_registered_without_drift() {
        let catalog: Vec<sousou_core::action::ActionDef> =
            serde_json::from_value(frozen_fixture_section("actions"))
                .expect("stage0 catalog actions section");
        let registry = crate::compose::build_registry();
        let missing: Vec<_> = catalog
            .iter()
            .filter(|a| !registry.contains(a.id.as_str()))
            .map(|a| a.id.to_string())
            .collect();
        assert!(missing.is_empty(), "unregistered frozen actions: {missing:?}");
        for def in &catalog {
            let actual = &registry.get(def.id.as_str()).unwrap().def;
            assert_eq!(actual, def, "action definition drift for {}", def.id);
        }
    }

    #[test]
    fn every_frozen_catalog_variable_is_projected_without_drift() {
        let fixture: Vec<sousou_core::action::VariableDef> =
            serde_json::from_value(frozen_fixture_section("variables"))
                .expect("stage0 catalog variables section");
        let registry = crate::compose::build_registry();
        let runtime = catalog(&registry);
        let missing: Vec<_> = fixture
            .iter()
            .filter(|v| !runtime.variables.iter().any(|x| x.key == v.key))
            .map(|v| v.key.clone())
            .collect();
        assert!(missing.is_empty(), "missing projected variables: {missing:?}");
        for expected in &fixture {
            let actual = runtime.variables.iter().find(|v| v.key == expected.key).unwrap();
            assert_eq!(actual, expected, "variable definition drift for {}", expected.key);
        }
    }



    #[test]
    fn runtime_catalog_validates_against_registered_actions() {
        let registry = crate::compose::build_registry();
        let catalog = catalog(&registry);
        assert!(catalog.variables.iter().any(|v| v.key == "充值金额"));
        // 旧「入口表」已删（§11 步骤 6）：命令表在 `commands::registry`（flow 注册表）。
        assert!(crate::commands::registry::engine().unwrap().command("recharge").is_some());
        let issues = catalog.validate();
        assert!(issues.is_empty(), "catalog issues: {issues:?}");
    }
}
