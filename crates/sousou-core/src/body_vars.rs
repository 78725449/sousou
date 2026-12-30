//! 文案模板 token 解析（`{品牌}` / `{频道}` / 动态变量）。
//!
//! 「命令是主体」之后不再有「结果区变量模板」/ 变量投影：`BodyVarKind` /
//! `BodyVarSpec` / `config_vars` / `editor_dynamic_vars` 已退役（2026-12-30）。
//! 本模块只剩**模板解析**（通知模板在用）：`config_key` / `config_value` /
//! `for_each_token` / `resolve_template` / `template_tokens`。

use crate::brand::Brand;
use std::collections::BTreeMap;

/// 归一化配置变量 key（中文规范名或英文别名），未知 key 返回 `None`。
/// 供 bot 侧模板校验复用。历史模板里的 `英文`/`latin` 映射到品牌名、`备用`/`backup` 映射到空串。
pub fn config_key(key: &str) -> Option<&'static str> {
    match key {
        "品牌" | "brand" | "英文" | "latin" => Some("品牌"),
        "频道" | "channel" => Some("频道"),
        "备用" | "backup" => Some("备用"),
        _ => None,
    }
}

pub(crate) fn config_value(key: &str, brand: &Brand) -> Option<String> {
    match config_key(key)? {
        "品牌" => Some(brand.name.clone()),
        "频道" => Some(brand.official_channel.clone()),
        "备用" => Some(String::new()),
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
