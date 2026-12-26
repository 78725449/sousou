//! 页面正文变量注册与解析（bot 侧门面）。
//!
//! 模板解析部分（`BodyVarKind` / `BodyVarSpec` / `config_vars` / `resolve_template_owned`
//! / `resolve_template` / `template_tokens`）已下沉到 `sousou-core::body_vars`，此处原样 re-export。
//! 依赖 bot 功能域变量声明（`crate::features::variables()`）的 `editor_dynamic_vars`
//! 与 `validate_page_template` 留在本模块。
//!
//! 正文 = 可编辑文案 + 变量 token：
//! - 配置变量：来自 `brand.rs`（系统设置 → 品牌配置）；
//! - 动态变量：由功能域变量声明提供，是否可用由页面 `inserted_variables` 决定。
//! 本模块不保存任何页面默认文案或页面模板映射。

pub use sousou_core::body_vars::{
    config_vars, resolve_template, resolve_template_owned, template_tokens, BodyVarKind, BodyVarSpec,
};

use sousou_core::body_vars::{config_key, for_each_token};

/// 当前功能域声明的动态变量列表（后台变量芯片与模板校验共用）。
pub fn editor_dynamic_vars() -> Vec<BodyVarSpec> {
    crate::features::variables()
        .into_iter()
        .map(|v| BodyVarSpec {
            key: v.key,
            label: v.title,
            description: v.description,
            kind: BodyVarKind::Dynamic,
            brand_field: String::new(),
            css_class: String::new(),
        })
        .collect()
}

/// 校验模板中的变量：配置变量 + 功能域声明的全局动态变量。
pub fn validate_page_template(template: &str, _template_key: &str, _module_key: Option<&str>) -> Result<(), String> {
    let allowed = editor_dynamic_vars();
    let mut err: Option<String> = None;
    for_each_token(template, |key| {
        if err.is_some() || config_key(key).is_some() || allowed.iter().any(|v| v.key == key) {
            return;
        }
        err = Some(format!("未知变量 {{{key}}}"));
    });
    match err { Some(e) => Err(e), None => Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_config_and_dynamic_tokens_in_one_pass() {
        let brand = crate::brand::Brand::default();
        let vars = std::collections::BTreeMap::from([("热搜词列表".to_string(), "1. 星际穿越 · 9次".to_string())]);
        let out = resolve_template_owned("🔥 {品牌}热搜\n{热搜词列表}", &brand, &vars);
        assert!(out.contains(&brand.name), "{out}");
        assert!(out.contains("星际穿越"), "{out}");
    }

    #[test]
    fn validation_uses_manifest_dynamic_variables_not_page_templates() {
        assert!(validate_page_template("{品牌} {热搜词列表}", "ignored", None).is_ok());
        assert!(validate_page_template("{不存在的变量}", "ignored", None).is_err());
    }

    #[test]
    fn dynamic_catalog_comes_from_registry() {
        let vars = editor_dynamic_vars();
        assert!(vars.iter().any(|v| v.key == "热搜词列表"));
        assert!(vars.iter().any(|v| v.key == "分类"));
    }
}
