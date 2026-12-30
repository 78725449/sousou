//! 渲染层（docs/command-subject-contract.md §2、§8）：屏幕 = 命令某一步的渲染。
//!
//! **唯一碰 Telegram 消息/键盘的地方**（地基阶段只定义中性屏幕形状，真正发消息的
//! teloxide 调用在后续步骤接入）。`flows` 不知道本模块存在。

use sousou_core::flow::store::NavButton;
use sousou_core::flow::{ButtonBinding, OwnerKind};

/// 一屏：纯文本 + 一行按钮（单层，没有子页）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Screen {
    pub text: String,
    pub buttons: Vec<ScreenButton>,
}

/// 屏幕上的一个按钮。绑定只有 `Command` / `Url` 两种（§2：没有 Page）。
///
/// `choice`（2026-12-30 补）：`Choose` 步骤的选项按钮——它不是「命令」也不是「外链」，
/// 而是「把 `option_id` 当作这一步的答案」。`Some(id)` 时回调数据是 `o:<id>`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenButton {
    pub id: String,
    pub label: String,
    pub binding: ButtonBinding,
    /// `Choose` 步骤的选项 id；`None` = 普通命令/外链按钮。
    pub choice: Option<String>,
}

/// `nav_button` 行 → 屏幕按钮（`binding_kind` 是 `command` / `url`）。
pub fn screen_button_from_row(row: &NavButton) -> ScreenButton {
    let binding = match row.binding_kind.as_str() {
        "url" => ButtonBinding::Url { url: row.binding_ref.clone() },
        _ => ButtonBinding::Command { command: row.binding_ref.clone() },
    };
    ScreenButton { id: row.id.to_string(), label: row.label.clone(), binding, choice: None }
}

/// 主页按钮：只取 `owner_kind = home` 的行（`command_step` 的按钮不属于主页）。
pub fn home_buttons(rows: &[NavButton]) -> Vec<NavButton> {
    rows.iter()
        .filter(|b| OwnerKind::parse(&b.owner_kind) == Some(OwnerKind::Home))
        .cloned()
        .collect()
}

/// 欢迎按钮：只取 `owner_kind = start_welcome` 的行。
pub fn welcome_buttons(rows: &[NavButton]) -> Vec<NavButton> {
    rows.iter()
        .filter(|b| OwnerKind::parse(&b.owner_kind) == Some(OwnerKind::StartWelcome))
        .cloned()
        .collect()
}

/// 主页屏幕：单层按钮列表（`owner_kind = home` 的 `nav_button` 行，已按 sort 排好）。
pub fn home_screen(buttons: &[NavButton]) -> Screen {
    Screen {
        text: String::new(),
        buttons: buttons.iter().map(screen_button_from_row).collect(),
    }
}

/// 欢迎屏幕：文案 + 键盘按钮（`owner_kind = start_welcome`）。
pub fn welcome_screen(text: &str, buttons: &[NavButton]) -> Screen {
    Screen {
        text: text.to_string(),
        buttons: buttons.iter().map(screen_button_from_row).collect(),
    }
}

/// 主页：从全部 `nav_button` 行渲染（自动只取 `owner_kind = home`）。
pub fn render_home(rows: &[NavButton]) -> Screen {
    home_screen(&home_buttons(rows))
}

/// 欢迎：从全部 `nav_button` 行渲染（自动只取 `owner_kind = start_welcome`）。
pub fn render_welcome(text: &str, rows: &[NavButton]) -> Screen {
    welcome_screen(text, &welcome_buttons(rows))
}

/// `ActionOutcome::Data { rows }` → 一段可读文本（`Call` 步的结果要发出去）。
///
/// rows 的键不统一（`keyword`/`rank`、`title`、`label`/`url`…），所以这里只做
/// **通用**渲染：每行把字段按「有 label 用 label，否则用第一个字符串字段」拼一行；
/// 空 rows → 空串（调用方不发消息）。
pub fn data_rows_text(rows: &[std::collections::BTreeMap<String, serde_json::Value>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let mut lines = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let label = row
            .get("title")
            .or_else(|| row.get("label"))
            .or_else(|| row.get("keyword"))
            .or_else(|| row.get("text"))
            .and_then(|v| v.as_str());
        let line = match label {
            Some(l) => {
                // 有 rank 的榜单/关键词行带上名次。
                match row.get("rank").and_then(|v| v.as_i64()) {
                    Some(r) => format!("{}. {}", r, l),
                    None => format!("{}. {}", i + 1, l),
                }
            }
            None => row
                .values()
                .filter_map(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string())))
                .collect::<Vec<_>>()
                .join(" · "),
        };
        if !line.trim().is_empty() {
            lines.push(line);
        }
    }
    lines.join("
")
}

/// `Screen` → Telegram 内联键盘（**唯一**把屏幕按钮变成 teloxide 对象的地方）。
///
/// 绑定只有两种（§2）：`Command` 生成回调数据 `c:<command>`（由 entry 层解回命令名），
/// `Url` 直接发外链按钮；没有按钮 → `None`（不挂 reply_markup）。
pub fn screen_buttons(screen: &Screen) -> Option<teloxide::types::InlineKeyboardMarkup> {
    use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};
    if screen.buttons.is_empty() {
        return None;
    }
    let mut row: Vec<InlineKeyboardButton> = Vec::new();
    for b in &screen.buttons {
        // `Choose` 选项：回调数据 `o:<option_id>`（由 callbacks 层喂回当前 session 的这一步）。
        if let Some(choice) = &b.choice {
            row.push(InlineKeyboardButton::callback(b.label.clone(), format!("o:{choice}")));
            continue;
        }
        match &b.binding {
            ButtonBinding::Url { url } => {
                if let Ok(parsed) = url.parse() {
                    row.push(InlineKeyboardButton::url(b.label.clone(), parsed));
                }
            }
            ButtonBinding::Command { command } => {
                row.push(InlineKeyboardButton::callback(b.label.clone(), format!("c:{command}")));
            }
        }
    }
    if row.is_empty() {
        return None;
    }
    Some(InlineKeyboardMarkup::new(vec![row]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(kind: &str, binding_kind: &str, binding_ref: &str) -> NavButton {
        NavButton {
            id: 1,
            menu_id: 1,
            owner_kind: kind.into(),
            owner_id: String::new(),
            binding_kind: binding_kind.into(),
            binding_ref: binding_ref.into(),
            label: "按钮".into(),
            sort: 0,
        }
    }

    #[test]
    fn home_is_a_single_layer_button_list() {
        let screen = home_screen(&[
            button("home", "command", "rank"),
            button("home", "url", "https://t.me/x"),
        ]);
        assert_eq!(screen.buttons.len(), 2);
        assert_eq!(
            screen.buttons[0].binding,
            ButtonBinding::Command { command: "rank".into() }
        );
        assert_eq!(
            screen.buttons[1].binding,
            ButtonBinding::Url { url: "https://t.me/x".into() }
        );
    }

    /// 2026-12-30：`Choose` 步的选项按钮 → 回调 `o:<option_id>`（不是 `c:`）。
    #[test]
    fn choose_option_buttons_use_o_prefix() {
        let screen = Screen {
            text: "选一个".into(),
            buttons: vec![ScreenButton {
                id: "hot".into(),
                label: "热门关键词".into(),
                binding: ButtonBinding::Command { command: String::new() },
                choice: Some("hot".into()),
            }],
        };
        let kb = screen_buttons(&screen).expect("有按钮");
        let btn = &kb.inline_keyboard[0][0];
        assert_eq!(btn.text, "热门关键词");
        match &btn.kind {
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d) => assert_eq!(d, "o:hot"),
            other => panic!("expected callback data, got {other:?}"),
        }
    }

    #[test]
    fn welcome_carries_text_and_buttons() {
        let screen = welcome_screen("欢迎", &[button("start_welcome", "command", "help")]);
        assert_eq!(screen.text, "欢迎");
        assert_eq!(screen.buttons.len(), 1);
    }
}
