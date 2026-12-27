//! V5 menu runtime：变量/输入解析与交互令牌铸造（`v5_runtime` 的数据层）。
//!
//! 从 `v5_runtime.rs` 拆出：这里只做「绑定取值 → 输入校验 → 令牌铸造」这类纯
//! 数据变换，不持有渲染状态，也不决定布局。渲染主链仍在 `v5_runtime`。
//!
//! 这些项全部是 `pub(crate)`：`v5_runtime` 用 `pub use` 把它原本的 `mod tests`
//! 需要的名字（`value_text` / `pending_token` / `resolve_binding` /
//! `validate_inputs` / `merged_inputs`）导回原路径，所以 `use super::*` 行为不变。

use serde_json::Value;
use sousou_core::action::{VariableDef, VariableInputBinding};

use crate::actions::interaction::{self, InteractionPayload};

pub(crate) fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(crate) fn resolve_binding(
    row: &std::collections::BTreeMap<String, Value>,
    binding: &VariableInputBinding,
) -> Option<Value> {
    match binding {
        VariableInputBinding::ItemField { key } => row.get(key).cloned(),
        VariableInputBinding::Literal { value } => Some(value.clone()),
    }
}

pub(crate) fn validate_inputs(
    def: &sousou_core::action::ActionDef,
    inputs: &std::collections::BTreeMap<String, Value>,
) -> Result<(), String> {
    for (key, value) in inputs {
        let Some(field) = def.input.fields.iter().find(|f| f.key == *key) else {
            return Err(format!("动作 `{}` 不接受输入字段 `{key}`", def.id));
        };
        let ok = match &field.kind {
            sousou_core::action::ValueKind::Text => value.is_string(),
            sousou_core::action::ValueKind::Number => {
                value.is_number() || value.as_str().is_some_and(|v| v.parse::<i64>().is_ok())
            }
            sousou_core::action::ValueKind::Bool => {
                value.is_boolean() || value.as_str().is_some_and(|v| v.parse::<bool>().is_ok())
            }
            sousou_core::action::ValueKind::Select { options } => value
                .as_str()
                .is_some_and(|v| options.iter().any(|o| o.value == v)),
        };
        if !ok {
            return Err(format!("动作 `{}` 输入 `{key}` 类型不匹配", def.id));
        }
    }
    Ok(())
}

pub(crate) fn merged_inputs(
    variable: &VariableDef,
    override_inputs: Option<&std::collections::BTreeMap<String, Value>>,
) -> std::collections::BTreeMap<String, Value> {
    let mut inputs = variable.producer_inputs.clone();
    if let Some(overrides) = override_inputs {
        for (k, v) in overrides {
            inputs.insert(k.clone(), v.clone());
        }
    }
    inputs
}

/// Tokens minted while rendering one page. Nothing is written to storage until
/// the whole page is built, so one render costs one write pass (`join_all`)
/// instead of one storage round-trip per button interleaved with the build.
pub(crate) type PendingInteractions = Vec<interaction::PendingInteraction>;

pub(crate) fn pending_token(
    pending: &mut PendingInteractions,
    preview: bool,
    payload: InteractionPayload,
) -> String {
    let ttl = if preview {
        interaction::PREVIEW_INTERACTION_TOKEN_TTL_MS
    } else {
        interaction::INTERACTION_TOKEN_TTL_MS
    };
    let item = interaction::mint_pending_with_ttl(payload, ttl);
    let token = item.token.clone();
    pending.push(item);
    token
}
