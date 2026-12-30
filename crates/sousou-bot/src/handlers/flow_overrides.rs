//! `copy_override` 的「叠加」规则（§3 话术：默认在代码、编排只写覆盖）。
//!
//! 三步（全部纯函数，DB 读取由调用方做）：
//! 1. 代码默认值来自 `CommandCopy`（`engine().copy_for(..)`）；
//! 2. `copy_override` 行按 `(target_kind, target_id, field)` 命中即**替换**；
//! 3. 结果再经 `Brand::expand` 展开 `{品牌}` / `{频道}` 等占位符。
//!
//! 本模块只做 2 与 3 的纯逻辑——runtime（`flow_runtime::screen_for_run`）、
//! preview（`preview_bot_command_step`）、以及命令菜单投影共用同一套，
//! 避免「编排页看到的是覆盖后的值，真实 Bot 回复却是代码默认」（2026-12-31 补）。

use sousou_core::flow::CopyOverride;

/// 取一个覆盖值（每秒/每条都走一遍也够快：行数是个位数；不建索引）。
fn hit<'a>(
    overrides: &'a [CopyOverride],
    kind: &str,
    target_id: &str,
    field: &str,
) -> Option<&'a str> {
    overrides
        .iter()
        .find(|o| o.target_kind == kind && o.target_id == target_id && o.field == field)
        .map(|o| o.value.as_str())
        .filter(|v| !v.trim().is_empty())
}

/// 一步的正文：`step.<id>.prompt`（非空）> `step.<id>.title`（非空）> 代码默认。
pub fn step_text<'a>(overrides: &'a [CopyOverride], step_id: &str, base: &'a str) -> &'a str {
    hit(overrides, "step", step_id, "prompt")
        .or_else(|| hit(overrides, "step", step_id, "title"))
        .unwrap_or(base)
}

/// 一个按钮 / 选项的 label：`button.<id>.label` > 代码默认。
pub fn button_label<'a>(overrides: &'a [CopyOverride], button_id: &str, base: &'a str) -> &'a str {
    hit(overrides, "button", button_id, "label").unwrap_or(base)
}

/// 一条命令的描述：`command.description` > 代码默认。
pub fn command_description<'a>(
    overrides: &'a [CopyOverride],
    command: &str,
    base: &'a str,
) -> &'a str {
    hit(overrides, "command", command, "description").unwrap_or(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ov(kind: &str, id: &str, field: &str, value: &str) -> CopyOverride {
        CopyOverride {
            menu_id: 1,
            target_kind: kind.into(),
            target_id: id.into(),
            field: field.into(),
            value: value.into(),
        }
    }

    #[test]
    fn override_beats_default_and_empty_falls_back() {
        let ovs = vec![ov("step", "ask1", "prompt", "编排改的正文")];
        assert_eq!(step_text(&ovs, "ask1", "代码默认"), "编排改的正文");
        assert_eq!(step_text(&ovs, "ask2", "代码默认"), "代码默认");
        // 空值 = 撤销 → 回到默认
        let empty = vec![ov("step", "ask1", "prompt", "  ")];
        assert_eq!(step_text(&empty, "ask1", "代码默认"), "代码默认");
    }

    #[test]
    fn prompt_beats_title_for_step_text() {
        let ovs = vec![ov("step", "s", "title", "标题覆盖"), ov("step", "s", "prompt", "正文覆盖")];
        assert_eq!(step_text(&ovs, "s", "默认"), "正文覆盖");
        let title_only = vec![ov("step", "s", "title", "标题覆盖")];
        assert_eq!(step_text(&title_only, "s", "默认"), "标题覆盖");
    }

    #[test]
    fn button_and_command_targets_are_separate() {
        let ovs = vec![
            ov("button", "btn1", "label", "新按钮"),
            ov("command", "help", "description", "新描述"),
        ];
        assert_eq!(button_label(&ovs, "btn1", "默认按钮"), "新按钮");
        assert_eq!(button_label(&ovs, "btn2", "默认按钮"), "默认按钮");
        assert_eq!(command_description(&ovs, "help", "默认描述"), "新描述");
    }
}
