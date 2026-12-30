//! Feature modules: each domain registers atomic actions here.
//!
//! Feature code owns action definitions, handlers and input handlers for one
//! business domain. The menu engine only references ids.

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
use sousou_core::action::OrchestrationCatalog;

/// 能力插件表：**唯一**的登记表（声明 / 注册都从这里驱动）。
///
/// 加一个新能力 = 在 `features/<域>/` 建目录 + 在本表加一行
/// （守卫 `every_feature_module_is_registered_in_register_all` 会检查目录是否在册）。
///
/// - `register`：把自己的 `ActionDef` 注册进 `ActionRegistry`
///
/// 变量投影（`variables` / `VariableDef`）已随「命令是主体」退役（2026-12-30）：
/// 流程是代码声明的，不需要「结果区变量模板」。
pub struct Capability {
    pub id: &'static str,
    pub register: fn(&mut ActionRegistry),
}

/// 全部能力（顺序 = 菜单里的展示顺序）。
pub const CAPABILITIES: &[Capability] = &[
    Capability { id: "system", register: system::register },
    Capability { id: "wallet", register: wallet::register },
    Capability { id: "earn", register: earn::register },
    Capability { id: "growth", register: growth::register },
    Capability { id: "group", register: group::register },
    Capability { id: "clone", register: clone::register },
    Capability { id: "ads", register: ads::register },
    Capability { id: "report", register: report::register },
    Capability { id: "submission", register: submission::register },
    Capability { id: "hot", register: hot::register },
    Capability { id: "assets", register: assets::register },
    Capability { id: "discover", register: discover::register },
    Capability { id: "ranking", register: ranking::register },
    Capability { id: "search", register: search::register },
];

/// Startup registration entry. Unknown/duplicate action ids fail loudly in
/// `ActionRegistry::register`; no feature may register a second dispatcher.
pub fn register_all(registry: &mut ActionRegistry) {
    for cap in CAPABILITIES {
        (cap.register)(registry);
    }
}

/// Project the registered handlers into the frozen catalog consumed by the menu editor.
///
/// `entrypoints` / `variables` 两段已退役（2026-12-30）：命令表在 `commands::registry`（flow），
/// 变量模板没有消费者了 → `catalog` 只投影 `actions`。
pub fn catalog(registry: &ActionRegistry) -> OrchestrationCatalog {
    OrchestrationCatalog { actions: registry.defs(), entrypoints: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn runtime_catalog_validates_against_registered_actions() {
        let registry = crate::compose::build_registry();
        let catalog = catalog(&registry);
        // 旧「入口表」已删（§11 步骤 6）：命令表在 `commands::registry`（flow 注册表）。
        assert!(crate::commands::registry::engine().unwrap().command("recharge").is_some());
        let issues = catalog.validate();
        assert!(issues.is_empty(), "catalog issues: {issues:?}");
    }
}
