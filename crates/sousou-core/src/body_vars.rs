//! 页面正文变量注册与解析（模板解析部分）。
//!
//! 正文 = 可编辑文案 + 变量 token：
//! - 配置变量：来自 `brand.rs`（系统设置 → 品牌配置）；
//! - 动态变量：由功能域变量声明提供，是否可用由页面 `inserted_variables` 决定。
//! 本模块不保存任何页面默认文案或页面模板映射。
//!
//! 说明：动态变量目录（`editor_dynamic_vars`）与模板校验（`validate_page_template`）
//! 依赖 bot 侧的功能域变量声明，因此留在 `sousou-bot`；本模块只提供变量类型、
//! 配置变量目录、token 遍历与单遍模板解析。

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

/// 归一化配置变量 key（中文规范名或英文别名），未知 key 返回 `None`。
/// 供 bot 侧模板校验复用。
pub fn config_key(key: &str) -> Option<&'static str> {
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

/// 遍历模板中的合法 `{token}`（非空、≤32 字节、不含空白与花括号）。
/// 供 bot 侧模板校验复用。
pub fn for_each_token<'a>(template: &'a str, mut f: impl FnMut(&'a str)) {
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
    fn unknown_tokens_are_kept_verbatim() {
        let brand = Brand::default();
        let vars = BTreeMap::new();
        let out = resolve_template_owned("{不存在的变量} {品牌}", &brand, &vars);
        assert!(out.starts_with("{不存在的变量} "), "{out}");
        assert!(out.contains(&brand.name), "{out}");
    }

    #[test]
    fn template_tokens_lists_braced_tokens() {
        assert_eq!(template_tokens("{品牌} 与 {频道}"), vec!["品牌".to_string(), "频道".to_string()]);
        assert!(template_tokens("{含 空格}").is_empty());
    }
}
