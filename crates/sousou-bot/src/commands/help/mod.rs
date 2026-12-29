//! `/help` 命令（docs/command-subject-contract.md §7 七步的第一条样板）。
//!
//! 一条命令 = 一个目录：声明（`command`）+ 流程骨架（`flow`）+ 默认文案（`copy`）。
//! 单步 `Show`，不需要端口、不需要会话。

use std::collections::BTreeMap;

use sousou_core::flow::{
    CommandCopy, CommandSpec, FlowDef, EntryScope, FlowStep, ShowStep, StepCopy,
};

/// 命令声明（§7 第 1 步）：只声明「我是谁、谁能用、我的流程是哪条」。
pub fn command() -> CommandSpec {
    CommandSpec {
        name: "help".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "帮助".into(),
        flow: "help.show".into(),
    }
}

/// 流程骨架（§7 第 2 步）：单步 `Show`（一屏静态内容）。
pub fn flow() -> FlowDef {
    FlowDef {
        id: "help.show".into(),
        steps: vec![FlowStep::Show(ShowStep { id: "help".into(), next: None, buttons: vec![] })],
    }
}

/// 默认文案（§7 第 2 步顺带写）：写流程那一步时本来就在那一步里；
/// 编排只存与默认不同的覆盖项（§3）。
pub fn copy() -> CommandCopy {
    let mut steps = BTreeMap::new();
    steps.insert(
        "help".to_string(),
        StepCopy {
            title: "帮助".into(),
            prompt: "❓ {品牌} 使用帮助\n\n💡 最快的用法：直接给我发送一个关键词，立即搜索群组、频道、视频。\n\n\
                     {品牌} 也是群主和频道主的增长工具。\n\n\
                     🔍 找资源：搜索群组、频道、视频、音乐和帖子\n\
                     📥 收录群/频道：进入 {品牌} 搜索流量池，让更多用户能找到你\n\
                     🛡 管理群/频道：反垃圾、验证、统计与运营\n\
                     📈 增长与曝光：查看曝光、使用自荐、互推和助力\n\
                     💲 营销与赚钱：购买流量或参与推广收益\n\n\
                     认准 {品牌} 永久用户名：@机器人用户名"
                .into(),
            placeholder: String::new(),
            hint: String::new(),
        },
    );
    CommandCopy {
        description: "帮助".into(),
        entry_hint: "发送 /help 查看 {品牌} 使用帮助".into(),
        steps,
        buttons: BTreeMap::new(),
    }
}
