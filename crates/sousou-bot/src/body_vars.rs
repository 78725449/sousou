//! 页面正文变量注册与解析（唯一实现）。
//!
//! 正文 = 可编辑文案 + 变量 token：
//! - 配置变量：来自 `brand.rs`（系统设置 → 品牌配置）；
//! - 动态变量：由功能域变量声明提供，是否可用由页面 `inserted_variables` 决定。
//! 本模块不保存任何页面默认文案或页面模板映射。

use crate::brand::Brand;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BodyVarKind {
    Config,
    Dynamic,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BodyVarSpec {
    pub key: String,
    pub label: String,
    pub description: String,
    pub kind: BodyVarKind,
    /// Brand config field name for config vars (empty for dynamic vars).
    #[serde(default)]
    pub brand_field: String,
    /// Presentation class for the token chip (empty for dynamic vars).
    #[serde(default)]
    pub css_class: String,
}

fn config_spec(key: &str, label: &str, description: &str, brand_field: &str, css_class: &str) -> BodyVarSpec {
    BodyVarSpec {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        kind: BodyVarKind::Config,
        brand_field: brand_field.into(),
        css_class: css_class.into(),
    }
}

/// 配置变量（系统设置 → 品牌配置；全局可用）。
pub fn config_vars() -> &'static [BodyVarSpec] {
    static VARS: std::sync::OnceLock<Vec<BodyVarSpec>> = std::sync::OnceLock::new();
    VARS.get_or_init(|| {
        vec![
            config_spec("品牌", "品牌名", "系统设置 → 品牌配置：品牌名（中文）", "name", "var-brand"),
            config_spec("英文", "英文名", "系统设置 → 品牌配置：英文名", "latin", "var-latin"),
            config_spec("频道", "官方频道", "系统设置 → 品牌配置：官方频道", "official_channel", "var-channel"),
            config_spec("备用", "备用机器人", "系统设置 → 品牌配置：备用机器人", "backup_bot", "var-backup"),
        ]
    })
}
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

fn config_key(key: &str) -> Option<&'static str> {
    match key {
        "品牌" | "brand" => Some("品牌"),
        "英文" | "latin" => Some("英文"),
        "频道" | "channel" => Some("频道"),
        "备用" | "backup" => Some("备用"),
        _ => None,
    }
}

pub(crate) fn config_value(key: &str, brand: &Brand) -> Option<String> {
    match config_key(key)? {
        "品牌" => Some(brand.name.clone()),
        "英文" => Some(brand.latin.clone()),
        "频道" => Some(brand.official_channel.clone()),
        "备用" => Some(brand.backup_bot.clone()),
        _ => None,
    }
}

fn for_each_token<'a>(template: &'a str, mut f: impl FnMut(&'a str)) {
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(rel) = template[i + 1..].find('}') {
                let end = i + 1 + rel;
                let inner = &template[i + 1..end];
                if !inner.is_empty()
                    && inner.len() <= 32
                    && !inner.chars().any(|c| c.is_whitespace() || c == '{' || c == '}')
                {
                    f(inner);
                    i = end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn resolve_template_with(
    template: &str,
    mut lookup: impl FnMut(&str) -> Option<String>,
) -> String {
    let mut out = String::with_capacity(template.len() + 32);
    let bytes = template.as_bytes();
    let mut i = 0;
    let mut plain_start = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(rel) = template[i + 1..].find('}') {
                let end = i + 1 + rel;
                let inner = &template[i + 1..end];
                let valid = !inner.is_empty()
                    && inner.len() <= 32
                    && !inner.chars().any(|c| c.is_whitespace() || c == '{' || c == '}');
                if valid {
                    if let Some(val) = lookup(inner) {
                        out.push_str(&template[plain_start..i]);
                        out.push_str(&val);
                        i = end + 1;
                        plain_start = i;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out.push_str(&template[plain_start..]);
    out
}

/// 渲染模板（拥有所有权的动态变量 map；供渲染计划/后台预览复用）。
pub fn resolve_template_owned(template: &str, brand: &Brand, vars: &BTreeMap<String, String>) -> String {
    resolve_template_with(template, |key| config_value(key, brand).or_else(|| vars.get(key).cloned()))
}

/// 渲染模板：配置变量优先，其后是动态变量；未知 token 原样保留。
pub fn resolve_template(template: &str, brand: &Brand, vars: &BTreeMap<&'static str, String>) -> String {
    resolve_template_with(template, |key| config_value(key, brand).or_else(|| vars.get(key).cloned()))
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

/// 模板 token 列表（测试/检查用）。
pub fn template_tokens(template: &str) -> Vec<String> {
    let mut out = Vec::new();
    for_each_token(template, |key| out.push(key.to_string()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_config_and_dynamic_tokens_in_one_pass() {
        let brand = Brand::default();
        let vars = BTreeMap::from([("热搜词列表".to_string(), "1. 星际穿越 · 9次".to_string())]);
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
