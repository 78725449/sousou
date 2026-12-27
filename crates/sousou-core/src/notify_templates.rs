//! 通知模板目录（默认文案）与覆盖值读写（已从 `sousou-bot::notify` 下沉）。
//!
//! 边界：
//! - 本模块只放「模板数据 + 覆盖值读写 + effective_template + vars_from_json」；
//!   默认文案、变量白名单、模板校验全是纯数据/纯函数，只依赖 core 自己的
//!   `brand::Brand` / `body_vars` / `StorageRepository`，因此 admin 与 bot 都能直接用；
//! - 通知事件入队（`enqueue_notify_event` / `NotifyEvent` / 发送策略）仍在
//!   `sousou_core::notify`；
//! - `sousou-bot::notify` 只做 re-export，不再重复实现。
//!
//! 覆盖值存 `app_settings.notify_templates`（JSON map），系统设置页可编辑、可恢复默认。

use crate::body_vars::{resolve_template, template_tokens};
use crate::brand::Brand;
use crate::StorageRepository;
use serde::Serialize;
use std::collections::BTreeMap;

/// `app_settings` 中保存通知模板覆盖值的 key。
pub const SETTINGS_KEY: &str = "notify_templates";

/// 通知模板目录（key / 名称 / 默认文案 / 允许的动态变量）。
#[derive(Debug, Clone, Serialize)]
pub struct NotifyTemplateSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub default: &'static str,
    pub vars: &'static [&'static str],
}

pub const TEMPLATES: &[NotifyTemplateSpec] = &[
    NotifyTemplateSpec {
        key: "admission_approved",
        label: "收录通过",
        description: "频道/群组收录审核通过后通知提交人",
        default: "✅ <b>收录通过</b>\n\n{频道名} 已通过收录审核，评级 {评级}。\n后续会进入对应榜单并持续更新。",
        vars: &["频道名", "评级"],
    },
    NotifyTemplateSpec {
        key: "collector_stopped",
        label: "增量采集已停止",
        description: "Bot 被移出或被取消管理员后通知群主/频道主，提示增量采集已停止",
        default: "⚠️ <b>增量采集已停止</b>\n\n{频道名}\n原因：{原因}\n请将机器人重新设为管理员以恢复增量采集。",
        vars: &["频道名", "原因"],
    },
    NotifyTemplateSpec {
        key: "admission_rejected",
        label: "收录驳回",
        description: "频道/群组收录审核驳回后通知提交人（带原因）",
        default: "❌ <b>收录未通过</b>\n\n{频道名}\n原因：{原因}",
        vars: &["频道名", "原因"],
    },
    NotifyTemplateSpec {
        key: "user_banned",
        label: "账号封禁",
        description: "后台封禁用户后通知本人",
        default: "⛔ <b>账号已被限制</b>\n\n原因：{原因}",
        vars: &["原因"],
    },
    NotifyTemplateSpec {
        key: "user_unbanned",
        label: "解除封禁",
        description: "后台解除封禁后通知本人",
        default: "✅ <b>账号已恢复正常</b>\n\n你可以继续使用搜索与相关功能。",
        vars: &[],
    },
    NotifyTemplateSpec {
        key: "withdrawal_paid",
        label: "提现已打款",
        description: "提现打款完成后通知申请人",
        default: "✅ <b>提现已打款</b>\n\n金额：{金额} USDT\n链：{链}\n交易哈希：<code>{哈希}</code>",
        vars: &["金额", "链", "哈希"],
    },
    NotifyTemplateSpec {
        key: "withdrawal_rejected",
        label: "提现被驳回",
        description: "提现驳回后通知申请人（金额已退回收益余额）",
        default: "❌ <b>提现被驳回</b>\n\n金额：{金额} USDT（已退回收益余额）\n原因：{原因}",
        vars: &["金额", "原因"],
    },
    NotifyTemplateSpec {
        key: "sub_bot_drift",
        label: "子 Bot 资料不一致",
        description: "克隆机器人资料漂移被停用时通知受益人",
        default: "⚠️ <b>机器人资料不一致</b>\n\n@{机器人用户名} 的资料与平台要求不一致（{字段}）。\n请在 @BotFather 恢复包含品牌关键词的名称，并同步平台简介/描述；重新对齐前将暂停推广收益相关能力。",
        vars: &["机器人用户名", "字段"],
    },
    NotifyTemplateSpec {
        key: "keyword_rank_expiry",
        label: "关键词排名到期",
        description: "订阅的关键词名次到期时提醒（按钮由 payload 提供）",
        default: "🔔 <b>关键词排名广告位到期提醒</b>\n\n关键词：{关键词}\n名次：第{名次}名\n\n该名次已到期释放，可返回 <code>/key {关键词}</code> 查看最新名次与价格。",
        vars: &["关键词", "名次"],
    },
    NotifyTemplateSpec {
        key: "daily_digest",
        label: "每日日报",
        description: "订阅用户的每日发现日报（热词/新上榜/推荐），由 bot_jobs 每日推送",
        default: "📰 <b>{品牌} · 每日日报</b>\n\n{日期}\n\n🔥 今日热词\n{热词}\n\n🆕 新上榜\n{新上榜}\n\n🧭 为你推荐\n{推荐}\n\n回复关键词即可搜索；在 MiniApp 偏好设置中可退订。",
        vars: &["日期", "热词", "新上榜", "推荐"],
    },
];

pub fn spec(key: &str) -> Option<&'static NotifyTemplateSpec> {
    TEMPLATES.iter().find(|t| t.key == key)
}

pub fn default_template(key: &str) -> Option<&'static str> {
    spec(key).map(|s| s.default)
}

/// 模板允许的变量（配置变量全局可用 + 该模板声明的动态变量）。
pub fn allowed_vars(key: &str) -> Vec<&'static str> {
    // 品牌 = 菜单（三字段：name / official_channel / menu_button）；`{英文}` / `{备用}` 已随字段删除。
    let mut out: Vec<&'static str> = vec!["品牌", "频道"];
    if let Some(s) = spec(key) {
        out.extend(s.vars.iter().copied());
    }
    out
}

/// 校验模板变量是否合法（未知变量报错）。
pub fn validate(key: &str, template: &str) -> Result<(), String> {
    let allowed = allowed_vars(key);
    for tok in template_tokens(template) {
        if !allowed.iter().any(|v| *v == tok) {
            return Err(format!(
                "未知变量 {{{tok}}}（{} 可用：{}）",
                key,
                allowed.join(" ")
            ));
        }
    }
    Ok(())
}

/// 读取 `app_settings.notify_templates` 覆盖值（key → 模板文本）。
pub async fn load_overrides(storage: &dyn StorageRepository) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Ok(Some(v)) = storage.get_setting(SETTINGS_KEY).await {
        if let Some(obj) = v.as_object() {
            for (k, val) in obj {
                if let Some(s) = val.as_str() {
                    if !s.trim().is_empty() {
                        out.insert(k.clone(), s.to_string());
                    }
                }
            }
        }
    }
    out
}

/// 生效模板：覆盖值优先，否则默认文案。
pub fn effective_template(key: &str, overrides: &BTreeMap<String, String>) -> String {
    if let Some(v) = overrides.get(key) {
        if !v.trim().is_empty() {
            return v.clone();
        }
    }
    default_template(key).unwrap_or("").to_string()
}

/// 渲染通知文案（配置变量 + 调用方传入的动态变量）。
pub fn render(
    key: &str,
    brand: &Brand,
    vars: &BTreeMap<&'static str, String>,
    overrides: &BTreeMap<String, String>,
) -> String {
    let tpl = effective_template(key, overrides);
    resolve_template(&tpl, brand, vars)
}

/// 把 JSON 变量对象转成 `resolve_template` 需要的静态键 map。
pub fn vars_from_json(v: &serde_json::Value) -> BTreeMap<&'static str, String> {
    let mut out = BTreeMap::new();
    if let Some(obj) = v.as_object() {
        for (k, val) in obj {
            let s = match val {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Null => continue,
                other => other.to_string(),
            };
            // 动态变量 key 必须与模板注册表一致；这里用已知静态键匹配。
            if let Some(stat) = TEMPLATES
                .iter()
                .flat_map(|t| t.vars.iter())
                .find(|v| **v == k.as_str())
            {
                out.insert(*stat, s);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_have_unique_keys_and_valid_defaults() {
        let mut seen = std::collections::HashSet::new();
        for t in TEMPLATES {
            assert!(seen.insert(t.key), "duplicate notify template key {}", t.key);
            validate(t.key, t.default).unwrap_or_else(|e| panic!("{}: {e}", t.key));
            assert!(
                crate::notify::has_explicit_policy(t.key),
                "notify template {} must register a policy in core::notify::NOTIFY_POLICIES",
                t.key
            );
        }
    }

    #[test]
    fn override_wins_and_unknown_var_is_rejected() {
        let brand = Brand::default();
        let mut ov = BTreeMap::new();
        ov.insert("user_banned".to_string(), "封禁：{原因}".to_string());
        let mut vars = BTreeMap::new();
        vars.insert("原因", "刷量".to_string());
        assert_eq!(render("user_banned", &brand, &vars, &ov), "封禁：刷量");
        assert!(validate("user_banned", "{不存在}").is_err());
        assert!(validate("user_banned", "{品牌} {原因}").is_ok());
    }
}
