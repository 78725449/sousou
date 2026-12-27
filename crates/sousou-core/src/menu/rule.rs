//! 菜单规则引擎：`RuleFact` / `RuleOp` / `RuleCondition` 的求值。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleFact {
    UserRole,
    UserIsBanned,
    ChatType,
    BotId,
    BotUsername,
    Surface,
    TimeWindow,
    RolloutPercent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOp {
    Eq,
    Ne,
    In,
    NotIn,
    Gte,
    Lte,
    Exists,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleCondition {
    pub fact: RuleFact,
    pub op: RuleOp,
    #[serde(default)]
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub all: Vec<RuleCondition>,
}

impl Rule {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
}

#[derive(Debug, Clone, Default)]
pub struct RuleContext {
    pub user_role: String,
    pub user_is_banned: bool,
    pub chat_type: String,
    pub bot_id: i64,
    pub bot_username: String,
    pub surface: String,
    pub time_window: String,
    pub rollout_bucket: i64,
}

impl Rule {
    pub fn eval(&self, ctx: &RuleContext) -> bool {
        self.all.iter().all(|c| eval_condition(c, ctx))
    }

    pub fn hidden_reason(&self, ctx: &RuleContext) -> Option<String> {
        for c in &self.all {
            if !eval_condition(c, ctx) {
                return Some(format!("规则不满足：{}", fact_label(c.fact)));
            }
        }
        None
    }
}

fn fact_label(fact: RuleFact) -> &'static str {
    match fact {
        RuleFact::UserRole => "用户身份",
        RuleFact::UserIsBanned => "用户封禁状态",
        RuleFact::ChatType => "会话类型",
        RuleFact::BotId => "机器人 ID",
        RuleFact::BotUsername => "机器人用户名",
        RuleFact::Surface => "展示端",
        RuleFact::TimeWindow => "时间段",
        RuleFact::RolloutPercent => "灰度比例",
    }
}

fn eval_condition(c: &RuleCondition, ctx: &RuleContext) -> bool {
    let fact = match c.fact {
        RuleFact::UserRole => Value::String(ctx.user_role.clone()),
        RuleFact::UserIsBanned => Value::Bool(ctx.user_is_banned),
        RuleFact::ChatType => Value::String(ctx.chat_type.clone()),
        RuleFact::BotId => Value::Number(ctx.bot_id.into()),
        RuleFact::BotUsername => Value::String(ctx.bot_username.clone()),
        RuleFact::Surface => Value::String(ctx.surface.clone()),
        RuleFact::TimeWindow => Value::String(ctx.time_window.clone()),
        RuleFact::RolloutPercent => Value::Number(ctx.rollout_bucket.into()),
    };
    match c.op {
        RuleOp::Exists => !fact.is_null() && fact.as_str().map(|s| !s.is_empty()).unwrap_or(true),
        RuleOp::Eq => fact == c.value,
        RuleOp::Ne => fact != c.value,
        RuleOp::Gte => numeric(&fact).zip(numeric(&c.value)).map(|(a, b)| a >= b).unwrap_or(false),
        RuleOp::Lte => numeric(&fact).zip(numeric(&c.value)).map(|(a, b)| a <= b).unwrap_or(false),
        RuleOp::In => c
            .value
            .as_array()
            .map(|arr| arr.iter().any(|v| v == &fact))
            .unwrap_or(false),
        RuleOp::NotIn => c
            .value
            .as_array()
            .map(|arr| !arr.iter().any(|v| v == &fact))
            .unwrap_or(false),
    }
}

fn numeric(v: &Value) -> Option<f64> {
    v.as_f64()
}

pub type StyleMap = BTreeMap<String, crate::menu::StyleValue>;
