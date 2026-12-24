//! 页面正文模板与变量注册表（唯一实现）。
//!
//! 正文 = 可编辑文案 + 不可编辑变量 token：
//! - 配置变量：来自 `brand.rs`（系统设置 → 品牌配置）：`{品牌}` `{英文}` `{频道}` `{备用}`
//! - 动态变量：由各页面渲染器按当前实时数据填充（`{时间窗}` `{热搜词列表}` …）
//!
//! 规范模板以 `{key}` 形式保存（v3 `MenuDoc` page/root 模板），
//! Telegram、MiniApp、后台预览共用本模块解析与校验，禁止各端另写替换逻辑。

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
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub kind: BodyVarKind,
    /// 动态变量允许出现的模板 key；配置变量为空（全局可用）。
    #[serde(skip_serializing_if = "slice_is_empty")]
    pub templates: &'static [&'static str],
}

fn slice_is_empty(s: &&'static [&'static str]) -> bool {
    s.is_empty()
}

/// 配置变量（系统设置 → 品牌配置；全局可用）。
pub const CONFIG_VARS: &[BodyVarSpec] = &[
    BodyVarSpec { key: "品牌", label: "品牌名", description: "系统设置 → 品牌配置：品牌名（中文）", kind: BodyVarKind::Config, templates: &[] },
    BodyVarSpec { key: "英文", label: "英文名", description: "系统设置 → 品牌配置：英文名", kind: BodyVarKind::Config, templates: &[] },
    BodyVarSpec { key: "频道", label: "官方频道", description: "系统设置 → 品牌配置：官方频道", kind: BodyVarKind::Config, templates: &[] },
    BodyVarSpec { key: "备用", label: "备用机器人", description: "系统设置 → 品牌配置：备用机器人", kind: BodyVarKind::Config, templates: &[] },
];

/// 动态变量目录：每个变量声明适用模板，编辑器按当前页面过滤。
pub const DYNAMIC_VARS: &[BodyVarSpec] = &[
    BodyVarSpec { key: "时间窗", label: "热搜时间窗", description: "当前热搜时间窗名称（如今天 / 近三天 / 近七天）", kind: BodyVarKind::Dynamic, templates: &["hot_keywords"] },
    BodyVarSpec { key: "热搜词列表", label: "热搜词列表", description: "当前时间窗的热搜词列表；无搜索时回退运营热词或空态提示", kind: BodyVarKind::Dynamic, templates: &["hot_keywords"] },
    BodyVarSpec { key: "推荐位", label: "推荐位", description: "发现更多页顶部智能推荐位（统一项模型渲染）", kind: BodyVarKind::Dynamic, templates: &["category_list"] },
    BodyVarSpec { key: "分类提示", label: "分类提示", description: "发现更多页分类空态提示", kind: BodyVarKind::Dynamic, templates: &["category_list"] },
    BodyVarSpec { key: "榜单总览", label: "榜单总览", description: "当前选中榜单（四榜与内容子榜）的标题与当前页条目", kind: BodyVarKind::Dynamic, templates: &["ranking_index"] },
    BodyVarSpec { key: "榜单标题", label: "榜单标题", description: "当前榜单图标与标题", kind: BodyVarKind::Dynamic, templates: &["ranking_board"] },
    BodyVarSpec { key: "榜单条目", label: "榜单条目", description: "当前榜单当前页明细（每页 10 条）或空态", kind: BodyVarKind::Dynamic, templates: &["ranking_board"] },
    BodyVarSpec { key: "按钮名", label: "按钮名", description: "当前子菜单按钮名称", kind: BodyVarKind::Dynamic, templates: &["submenu"] },
    BodyVarSpec { key: "快捷创建", label: "快捷创建入口", description: "Telegram 托管机器人快捷创建链接（点击此处）", kind: BodyVarKind::Dynamic, templates: &["me_clone_bot"] },
    BodyVarSpec { key: "BotFather链接", label: "@BotFather 链接", description: "打开 @BotFather 的可点击链接", kind: BodyVarKind::Dynamic, templates: &["me_clone_bot"] },
    BodyVarSpec { key: "新建机器人命令", label: "/newbot 命令链接", description: "打开 @BotFather 并携带 /newbot 命令", kind: BodyVarKind::Dynamic, templates: &["me_clone_bot"] },
    BodyVarSpec { key: "当前Bot链接", label: "当前 Bot 链接", description: "当前机器人 @username 可点击链接（用于接收 BotFather 消息转发）", kind: BodyVarKind::Dynamic, templates: &["me_clone_bot"] },
    BodyVarSpec { key: "头像命令", label: "/setuserpic 命令链接", description: "打开 @BotFather 并携带 /setuserpic 命令", kind: BodyVarKind::Dynamic, templates: &["me_clone_bot"] },
    BodyVarSpec { key: "用户ID", label: "用户 ID", description: "当前用户 Telegram ID", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "用户昵称", label: "用户昵称", description: "当前用户 Telegram 昵称", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "营销余额", label: "营销余额", description: "营销余额（USDT，4 位小数）", kind: BodyVarKind::Dynamic, templates: &["me_overview", "me_marketing"] },
    BodyVarSpec { key: "联盟余额", label: "联盟余额", description: "联盟 / 奖励余额（USDT，4 位小数）", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "群组数", label: "群组数", description: "当前管理的群组数量", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "频道数", label: "频道数", description: "当前管理的频道数量", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "待办自荐", label: "待办自动自荐", description: "待办自动自荐数量", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "待办助力", label: "待办助力", description: "待办助力数量", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "增长建议", label: "增长建议", description: "「建议先做」的增长动作文案", kind: BodyVarKind::Dynamic, templates: &["me_overview"] },
    BodyVarSpec { key: "平台活跃统计", label: "平台活跃统计", description: "近 30 天平台搜索与活跃用户统计", kind: BodyVarKind::Dynamic, templates: &["me_marketing"] },
    BodyVarSpec { key: "账单列表", label: "账单列表", description: "最近充值订单列表或空态", kind: BodyVarKind::Dynamic, templates: &["me_bills"] },
    BodyVarSpec { key: "充值说明", label: "充值说明", description: "在线支付支持的网络/限额说明；未配置支付时为提示文案", kind: BodyVarKind::Dynamic, templates: &["me_usdt"] },
    BodyVarSpec { key: "奖励余额", label: "奖励余额", description: "推广/邀请/搜索返佣累计收益（USDT，4 位小数）", kind: BodyVarKind::Dynamic, templates: &["me_invite", "earn_follow"] },
    BodyVarSpec { key: "今日预估收益", label: "今日预估收益", description: "预计今日搜索收益（次日结算到奖励余额）", kind: BodyVarKind::Dynamic, templates: &["me_invite"] },
    BodyVarSpec { key: "一级邀请奖励", label: "一级邀请奖励", description: "有效邀请的一级奖励（USDT）", kind: BodyVarKind::Dynamic, templates: &["me_invite"] },
    BodyVarSpec { key: "二级邀请奖励", label: "二级邀请奖励", description: "有效邀请的二级奖励（USDT）", kind: BodyVarKind::Dynamic, templates: &["me_invite"] },
    BodyVarSpec { key: "一级搜索返佣", label: "一级搜索返佣", description: "好友单次有效搜索的一级返佣上限（USDT）", kind: BodyVarKind::Dynamic, templates: &["me_invite"] },
    BodyVarSpec { key: "二级搜索返佣", label: "二级搜索返佣", description: "好友单次有效搜索的二级返佣上限（USDT）", kind: BodyVarKind::Dynamic, templates: &["me_invite"] },
    BodyVarSpec { key: "首次奖励", label: "首次奖励", description: "关注官方频道首次奖励（USDT）", kind: BodyVarKind::Dynamic, templates: &["earn_follow"] },
    BodyVarSpec { key: "每日随机奖励", label: "每日随机奖励", description: "关注官方频道每日随机奖励范围（USDT）", kind: BodyVarKind::Dynamic, templates: &["earn_follow"] },
    BodyVarSpec { key: "群主收益余额", label: "群主收益余额", description: "群主收益余额（USDT，4 位小数）", kind: BodyVarKind::Dynamic, templates: &["me_invite", "me_assets_channel"] },
    BodyVarSpec { key: "邀请链接", label: "邀请链接", description: "当前用户的专属邀请链接", kind: BodyVarKind::Dynamic, templates: &["me_invite", "earn", "earn_share"] },
    BodyVarSpec { key: "经营总览", label: "经营总览", description: "增长台经营总览数据", kind: BodyVarKind::Dynamic, templates: &["me_growth"] },
    BodyVarSpec { key: "经营诊断", label: "经营诊断", description: "增长台经营诊断数据", kind: BodyVarKind::Dynamic, templates: &["me_growth"] },
    BodyVarSpec { key: "下一步建议", label: "下一步建议", description: "增长台下一步建议与优先推进对象", kind: BodyVarKind::Dynamic, templates: &["me_growth"] },
    BodyVarSpec { key: "资产统计", label: "资产统计", description: "增长报表资产与自荐统计", kind: BodyVarKind::Dynamic, templates: &["me_report"] },
    BodyVarSpec { key: "累计数据", label: "累计数据", description: "增长报表累计数据与近 7 天趋势", kind: BodyVarKind::Dynamic, templates: &["me_report"] },
    BodyVarSpec { key: "当前优先", label: "当前优先", description: "增长报表当前优先提示", kind: BodyVarKind::Dynamic, templates: &["me_report"] },
    BodyVarSpec { key: "当前带量前三", label: "带量前三", description: "增长报表当前带量前三资产", kind: BodyVarKind::Dynamic, templates: &["me_report"] },
    BodyVarSpec { key: "待召回统计", label: "待召回统计", description: "召回提醒统计抬头", kind: BodyVarKind::Dynamic, templates: &["me_recall"] },
    BodyVarSpec { key: "召回列表", label: "召回列表", description: "待召回对象明细或空态", kind: BodyVarKind::Dynamic, templates: &["me_recall"] },
    BodyVarSpec { key: "资产数量", label: "资产数量", description: "当前群组 / 频道数量", kind: BodyVarKind::Dynamic, templates: &["me_assets_group", "me_assets_channel"] },
    BodyVarSpec { key: "资产列表", label: "资产列表", description: "管理的群组 / 频道列表", kind: BodyVarKind::Dynamic, templates: &["me_assets_group", "me_assets_channel"] },
    BodyVarSpec { key: "机器人用户名", label: "机器人用户名", description: "当前机器人 @username（不含 @）", kind: BodyVarKind::Dynamic, templates: &["help", "help_search"] },
];

/// 全部模板的默认文案（`{key}` 占位由 `resolve_template` 解析）。
pub fn default_template(key: &str) -> Option<&'static str> {
    Some(match key {
        "root" => r#"🔍 发送关键词来寻找群组、频道或视频。
🚀 每月 500万+ 用户用 {英文} 搜遍全网
群组 · 频道 · 视频"#,
        "start_hint" => r#"👇 在输入框发送你想找的关键词"#,
        "submenu" => r#"<b>{按钮名}</b>"#,
        "hot_keywords" => r#"🔥 热搜榜 · {时间窗}

{热搜词列表}"#,
        "category_list" => r#"🧭 发现更多

{推荐位}

选择你感兴趣的类别：
{分类提示}"#,
        "ranking_index" => r#"{榜单总览}"#,
        "ranking_board" => r#"<b>{榜单标题}</b>

{榜单条目}"#,
        "me_overview" => r#"👤 <b>我的</b>
🆔 {用户ID} · {用户昵称}

💰 余额
营销 {营销余额} · 联盟 {联盟余额} · 邀请 0.0000
💸 提现：小程序提交，管理员审核。

🏘 我的群 {群组数} · 频道 {频道数}
📌 待办：自动自荐 {待办自荐} · 助力 {待办助力}
🎯 建议先做：{增长建议}"#,
        "me_marketing" => r#"📈 <b>{品牌} 营销中心</b>

🪙 营销余额: {营销余额} USDT

📊 <b>平台搜索活跃（近30天）</b>
{平台活跃统计}

👇 请选择广告类型"#,
        "me_bills" => r#"📜 <b>历史账单</b>
{账单列表}"#,
        "me_recharge" => r#"👇 请选择存款方式"#,
        "me_usdt" => r#"💳 <b>USDT (TRC20) 充值</b>

{充值说明}"#,
        "me_invite" => r#"💌 <b>邀请好友</b>

🎁 分享奖励：每邀请 1 个有效用户，奖励 {一级邀请奖励} USDT
🎁 二级分享奖励：好友再邀请 1 个有效用户，奖励 {二级邀请奖励} USDT
🎁 搜索奖励：好友每次使用搜索，最高奖励 {一级搜索返佣} USDT
🎁 二级搜索奖励：好友的好友搜索，奖励 {二级搜索返佣} USDT

💡 奖励余额满 30 USDT 可在小程序申请提现，管理员人工审核后处理
🛡️ 正常收益会继续累计；异常流量会在提现审核时复核
⚠️ 虚假用户/刷量会被封禁并取消违规收益

💰 奖励余额: {奖励余额}
💰 预计今日搜索收益: {今日预估收益}
👛 群主收益余额: {群主收益余额}

🔗 邀请链接（点击复制）：
<code>{邀请链接}</code>"#,
        "me_growth" => r#"🚀 <b>{品牌}增长台</b>
把搜索曝光、免费增长、付费放大和商业承接放在一个地方。

📊 <b>经营总览</b>
{经营总览}

🩺 <b>经营诊断</b>
{经营诊断}

{下一步建议}"#,
        "me_report" => r#"📈 <b>增长报表</b>
{资产统计}

📊 <b>累计数据</b>
{累计数据}

{当前优先}

🏆 <b>当前带量前三</b>
{当前带量前三}"#,
        "me_recall" => r#"🔔 <b>召回提醒</b>

{待召回统计}

{召回列表}"#,
        "me_assets_group" => r#"👥 <b>群组管理</b>

👇 以下是您的群组列表
添加时请核对目标群名；授权后可查看收录条件，按需配置群管。

共 {资产数量} 个
{资产列表}"#,
        "me_assets_channel" => r#"📣 <b>频道管理</b>

💰 待提现
≈ {群主收益余额} USDT
💡 提示：余额 >= 30 U 将在每月 5 日前自动提取到 Okpay 钱包。

👇 以下是您的频道列表
添加时请核对目标频道名；授权后会显示收录与增长条件。

共 {资产数量} 个
{资产列表}"#,
        "me_clone_bot" => r#"➕ <b>克隆{品牌}机器人</b>：

• 与平台共享菜单、搜索、收录与钱包能力
• 你将成为该克隆机器人的受益人，享有渠道收益分成
• 绑定后自动初始化机器人名称（须包含「{品牌}」或「{英文}」）与简介/描述
• 机器人工作前会校验名称/签名，触发使用规则将立即停用并通知你

快捷创建👉 {快捷创建} 并按照步骤操作。

如果上述方法对您无效，请按以下步骤操作：

• 前往 {BotFather链接}
• 启动机器人，发送 {新建机器人命令}
• 输入机器人名称
• 输入机器人用户名
• 将您从 BotFather 收到的消息转发给 {当前Bot链接}
• 完成！

📸 如果您想设置机器人头像，请向 {BotFather链接} 发送 {头像命令}，选择机器人，然后发送新图片。"#,
        "help" => r#"❓ <b>{品牌} 使用帮助</b>

💡 最快的用法：直接给我发送一个关键词，立即搜索群组、频道、视频。

{品牌} 也是群主和频道主的增长工具。选择你现在要做的事：

🔍 找资源：搜索群组、频道、视频、音乐和帖子
📥 收录群/频道：进入 {品牌} 搜索流量池，让更多用户能找到你
🛡 管理群/频道：反垃圾、验证、统计与运营
📈 增长与曝光：查看曝光、使用自荐、互推和助力
💲 营销与赚钱：购买流量或参与推广收益

认准 {品牌} 永久用户名：@{机器人用户名}"#,
        "help_search" => r#"🔍 <b>怎么使用 {品牌} 搜索</b>

私聊搜索
直接发送关键词，例如 电影、音乐、AI工具。结果支持群组、频道、视频、图片、音乐和帖子筛选。

在任意聊天中搜索
输入 @{机器人用户名} 关键词，从结果中点选并发送。

在群聊里搜索
发送 /s 关键词 或 /so 关键词。群主开启群内搜索后，也可以直接发送普通关键词。

查群/频道状态
把公开链接或 @用户名 直接发给 {品牌}，即可查看收录、权重、曝光和相似推荐。"#,
        "help_index" => r#"📕 <b>怎么收录群组或频道</b>

1. 群组或频道需要有可公开访问的链接
2. 把 {品牌} 添加为管理员，让资料和内容保持更新
3. 打开「群组管理」或「频道管理」检查状态
4. 满足条件后点击「提交收录」，通过审核即可进入公开搜索

频道还可以申请内容收录，让具体帖子、视频和图片直接获得搜索曝光。

💡 直接把群/频道链接发给 {品牌}，也能立即查看当前缺少哪一步。"#,
        "help_admin" => r#"🛡 <b>群组与频道管理</b>

群组
反广告、入群验证、强制关注、欢迎消息、新成员限制、警告/禁言/踢出、签到、红包、抽奖、群统计和群内搜索。

频道
收录状态、内容收录、定时发帖、自动按钮、互推、自荐、助力、曝光与转化数据。

管理员常用命令
/config 打开群设置 · /stats 查看统计
/warn 警告 · /mute 10m 禁言
/ban 封禁 · /del 删除消息
/submit 提交收录（需机器人管理员）· /report 举报违规

💡 管理命令需要在群内使用；处罚类命令请回复目标消息。"#,
        "help_growth" => r#"📈 <b>增长与曝光</b>

{品牌} 把群主和频道主的增长动作集中在「{品牌}增长台」：

📊 真实曝光：查看今日、昨日及近 7/30 天的群频道卡片曝光和频道内容曝光
🎖 {品牌} 权重：公开显示 0-10 评级，值越高代表综合评级越高；具体公式不公开
🔁 自动自荐：持续补充免费公开曝光
🤝 {品牌}互推：和同类群频道交换真实访客
⚡ 助力：邀请用户帮助目标获得更多曝光
💲 营销中心：用关键词/广告等产品放大流量

💡 先完成收录，再在增长台处理系统给出的唯一下一步。"#,
        "help_commands" => r#"⌨️ <b>{品牌} 常用命令</b>

私聊
/start 首页 · /help 使用帮助
/hotkeys 热搜 · /rank 群频道榜
/key 关键词 查询关键词广告价格
/stickers 贴纸库 · /invite 邀请好友
/recharge 充值 · /privacy 隐私政策
/submit 提交收录 · /report 举报 · /cancel 取消输入

群成员
/s 关键词 搜索 · /msgrank 今日发言榜
/mygroup 我的群资料（仅自己可见）
/verify 私聊发送，继续未完成的入群验证

群管理员
/config 设置 · /reload 刷新权限 · /stats 统计
/warn /warns /unwarn 警告管理
/tag 答疑志愿者 · /untag 清除
/grouptools 群工具卡 · /poll 投票 · /quiz 答题
/save 标题 加入群精华 · /guide 查看 · /guard 加强守群30分钟
/mute /unmute /ban /unban /kick /del 成员治理

💡 群内管理命令需要机器人具备管理员权限；标注筹备中的命令由统一能力页提示。"#,
        "help_announce" => r#"📰 <b>官方公告</b>

• {品牌} 搜索与收录持续开放，提交后进入审核队列。
• 群主收益按日结算，满额可在小程序申请提现，管理员人工复核。
• 官方频道：{频道}
• 备用机器人：{备用}"#,
        "earn" => r#"🎁 <b>来 {品牌} 一起赚奖励</b>

1) 邀请好友：每邀请 1 位有效好友即可获得奖励，好友产生有效搜索后可获得持续搜索返佣
2) 新手推广奖励：简介挂个人邀请链接，昵称含 {品牌}，首次各 +0.50 USDT，之后每日可领随机奖励
3) 关注官方频道：首次可领奖励，之后每日可领随机奖励

邀请链接：
<code>{邀请链接}</code>"#,
        "earn_share" => r#"🎁 <b>一键分享赚 USDT</b>

把邀请链接分享给好友，好友使用{品牌}搜索即可获得奖励。

邀请链接：
<code>{邀请链接}</code>"#,
        "earn_badge" => r#"🏷 <b>昵称新手推广奖励</b>

将 {品牌} 加入昵称，即可领取奖励。
首次领取 0.5 USDT，后续随机 0.01 ~ 0.05 USDT。参与期间每天最多领取一次。

轻触复制
<code>{品牌}</code>"#,
        "earn_bio" => r#"🏅 <b>个人简介推广奖励</b>

把个人邀请链接挂到 Telegram 简介，即可领取奖励。
首次领取 0.5 USDT，后续随机 0.01 ~ 0.05 USDT。参与期间每天最多领取一次。

轻触复制
<code>来{品牌}搜索，发现更多频道与群组</code>"#,
        "earn_follow" => r#"📢 <b>关注官方频道</b>

关注官方频道 {频道} 即可领取奖励。
首次奖励 {首次奖励} USDT；之后每日随机奖励 {每日随机奖励} USDT，每天最多领取一次。

💰 当前奖励余额: {奖励余额}"#,
        _ => return None,
    })
}

/// 模板 key → 可用动态变量规格列表。
pub fn dynamic_vars_for(template_key: &str) -> Vec<BodyVarSpec> {
    DYNAMIC_VARS
        .iter()
        .filter(|v| v.templates.iter().any(|t| *t == template_key))
        .cloned()
        .collect()
}

/// 全部模板 key（用于后台 schema 暴露默认模板，供编排器即时回显）。
pub fn all_template_keys() -> Vec<&'static str> {
    let mut out = Vec::new();
    for key in [
        "root", "start_hint", "submenu", "hot_keywords", "category_list", "ranking_index", "ranking_board",
        "me_overview", "me_marketing", "me_bills", "me_recharge", "me_usdt",
        "me_invite", "me_growth", "me_report", "me_recall", "me_assets_group", "me_assets_channel", "me_clone_bot",
        "help", "help_search", "help_index", "help_admin", "help_growth", "help_commands", "help_announce",
        "earn", "earn_share", "earn_badge", "earn_bio", "earn_follow",
    ] {
        if default_template(key).is_some() {
            out.push(key);
        }
    }
    out
}

/// 模板 key → 默认模板 map（后台 schema 用）。
pub fn all_templates() -> BTreeMap<&'static str, &'static str> {
    all_template_keys()
        .into_iter()
        .filter_map(|k| default_template(k).map(|t| (k, t)))
        .collect()
}

/// 模块页面 key → 正文模板 key（旧版节点正文编辑语义在 v3 的对应映射）。
/// 仅列出由 `tpl_view` 渲染的页面；纯数据/无模板页面返回 None。
pub fn page_template_key(page_key: &str) -> Option<&'static str> {
    Some(match page_key {
        "hot" => "hot_keywords",
        "discover" => "category_list",
        "ranking.overview" => "ranking_index",
        "ranking.newcomer" | "ranking.group" | "ranking.channel" | "ranking.video" => "ranking_board",
        "me.overview" => "me_overview",
        "me.marketing" => "me_marketing",
        "me.bills" => "me_bills",
        "me.recharge" => "me_recharge",
        "me.usdt" => "me_usdt",
        "me.invite" | "earn.invite" => "me_invite",
        "me.growth" => "me_growth",
        "me.report" => "me_report",
        "me.recall" => "me_recall",
        "assets.group" => "me_assets_group",
        "assets.channel" => "me_assets_channel",
        "clone.bot" => "me_clone_bot",
        "help.home" => "help",
        "help.search" => "help_search",
        "help.index" => "help_index",
        "help.admin" => "help_admin",
        "help.growth" => "help_growth",
        "help.commands" => "help_commands",
        "help.announce" => "help_announce",
        "earn.home" => "earn",
        "earn.share" => "earn_share",
        "earn.badge" => "earn_badge",
        "earn.bio" => "earn_bio",
        "earn.follow" => "earn_follow",
        _ => return None,
    })
}

/// 后台 schema 下发：页面 key → 模板 key，供编排器选择正文编辑器。
pub fn page_template_keys() -> BTreeMap<&'static str, &'static str> {
    [
        "hot", "discover", "ranking.overview", "ranking.newcomer", "ranking.group",
        "ranking.channel", "ranking.video", "me.overview", "me.marketing", "me.bills",
        "me.recharge", "me.usdt", "me.invite", "me.growth", "me.report", "me.recall",
        "assets.group", "assets.channel", "clone.bot", "help.home", "help.search",
        "help.index", "help.admin", "help.growth", "help.commands", "help.announce",
        "earn.home", "earn.share", "earn.invite", "earn.badge", "earn.bio", "earn.follow",
    ]
    .into_iter()
    .filter_map(|page| page_template_key(page).map(|tpl| (page, tpl)))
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

/// 解析单个变量 token（不含花括号）；未知变量返回 None。
pub fn resolve_var(key: &str, brand: &Brand, vars: &BTreeMap<&'static str, String>) -> Option<String> {
    config_value(key, brand).or_else(|| vars.get(key).cloned())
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

/// 渲染模板：先匹配配置变量与动态变量；未知 `{...}` 原样保留。
pub fn resolve_template(template: &str, brand: &Brand, vars: &BTreeMap<&'static str, String>) -> String {
    resolve_template_with(template, |key| resolve_var(key, brand, vars))
}

/// 渲染模板（拥有所有权的动态变量 map；供渲染计划/后台预览复用）。
pub fn resolve_template_owned(
    template: &str,
    brand: &Brand,
    vars: &BTreeMap<String, String>,
) -> String {
    resolve_template_with(template, |key| {
        config_value(key, brand).or_else(|| vars.get(key).cloned())
    })
}

/// 校验模板中的变量是否都合法（配置变量全局可用；动态变量必须属于该模板 key）。
pub fn validate_template(template: &str, template_key: &str) -> Result<(), String> {
    let allowed = dynamic_vars_for(template_key);
    let mut err: Option<String> = None;
    for_each_token(template, |key| {
        if err.is_some() {
            return;
        }
        if config_key(key).is_some() {
            return;
        }
        if allowed.iter().any(|v| v.key == key) {
            return;
        }
        err = Some(format!("未知变量 {{{key}}}（当前页面可用：{}）", {
            let mut names: Vec<&str> = allowed.iter().map(|v| v.key).collect();
            names.extend(["品牌", "英文", "频道", "备用"]);
            names.join(" ")
        }));
    });
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// 若模板中出现某动态变量，返回其 key 列表（测试/检查用）。
pub fn template_tokens(template: &str) -> Vec<String> {
    let mut out = Vec::new();
    for_each_token(template, |key| out.push(key.to_string()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&'static str, &str)]) -> BTreeMap<&'static str, String> {
        pairs.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    #[test]
    fn resolves_config_and_dynamic_tokens_in_one_pass() {
        let brand = Brand::default();
        let v = vars(&[("时间窗", "近三天"), ("热搜词列表", "1. 星际穿越 · 9次")]);
        let out = resolve_template(default_template("hot_keywords").unwrap(), &brand, &v);
        assert!(out.starts_with("🔥 热搜榜 · 近三天"), "{out}");
        assert!(out.contains("1. 星际穿越 · 9次"), "{out}");
        let help = resolve_template(default_template("help").unwrap(), &brand, &vars(&[("机器人用户名", "test_bot")]));
        assert!(help.contains("搜搜 使用帮助"), "{help}");
        assert!(help.contains("@test_bot"), "{help}");
    }

    #[test]
    fn unknown_tokens_stay_literal_at_runtime() {
        let brand = Brand::default();
        let out = resolve_template("A {不存在} B {品牌}", &brand, &BTreeMap::new());
        assert_eq!(out, "A {不存在} B 搜搜");
    }

    #[test]
    fn validates_variable_scope_per_template() {
        assert!(validate_template("🔥 {时间窗} {热搜词列表} {品牌}", "hot_keywords").is_ok());
        assert!(validate_template("🔥 {热搜词列表}", "help").is_err());
        assert!(validate_template("x {不存在}", "help").is_err());
        assert!(validate_template("x {brand}", "help").is_ok());
    }

    #[test]
    fn templates_expose_expected_vars() {
        let keys: Vec<&str> = dynamic_vars_for("hot_keywords").iter().map(|v| v.key).collect();
        assert_eq!(keys, vec!["时间窗", "热搜词列表"]);
        assert!(default_template("ranking_board").unwrap().contains("{榜单标题}"));
        assert!(all_templates().contains_key("root"));
        assert_eq!(page_template_key("hot"), Some("hot_keywords"));
        assert_eq!(page_template_key("me.overview"), Some("me_overview"));
        assert_eq!(page_template_key("earn.invite"), Some("me_invite"));
        assert_eq!(page_template_key("ads.center"), None);
    }
}
