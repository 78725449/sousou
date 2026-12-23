use super::registry::BlockSpec;

pub const SHARED_BLOCKS: &[BlockSpec] = &[
    BlockSpec { key: "shared.text_panel", module_key: "shared", title: "文字说明", description: "一段可编辑的说明文字", style: "shared_card" },
    BlockSpec { key: "shared.link_grid", module_key: "shared", title: "链接网格", description: "一组可点击链接按钮", style: "link_grid" },
    BlockSpec { key: "shared.numbered_list", module_key: "shared", title: "编号列表", description: "按顺序展示的条目", style: "shared_card" },
    BlockSpec { key: "shared.stat_row", module_key: "shared", title: "数据指标", description: "一组并排的数字指标", style: "stat_row" },
    BlockSpec { key: "shared.kv_summary", module_key: "shared", title: "键值摘要", description: "名称与数值的摘要", style: "shared_card" },
    BlockSpec { key: "shared.task_list", module_key: "shared", title: "待办清单", description: "带状态的条目列表", style: "shared_card" },
    BlockSpec { key: "shared.action_row", module_key: "shared", title: "操作按钮行", description: "一行并排的操作按钮", style: "action_row" },
    BlockSpec { key: "shared.pager_bar", module_key: "shared", title: "翻页条", description: "上一页/下一页", style: "pager_bar" },
];

pub fn shared_blocks() -> &'static [BlockSpec] {
    SHARED_BLOCKS
}
