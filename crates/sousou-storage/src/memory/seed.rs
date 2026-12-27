//! 内存后端的演示数据播种（`seed_demo_submissions`）：收录审核页的 demo 行 + 群能力示例。
//!
//! §3.3 / §5.3 T2：与「内存存储核心」不是一个概念，单独成文件。

use super::*;

impl MemoryStorage {
/// Demo console data: a few admission reviews across every flow/tier so the
/// 收录审核 page is explorable without a live bot.
pub(super) fn seed_demo_submissions(&self) {
    let now = Utc::now();
    let make = |id: i64,
                chat_id: i64,
                username: &str,
                title: &str,
                kind: &str,
                members: i32,
                flow_status: &str,
                tier: &str,
                hours_ago: i64| AdmissionReview {
        id,
        chat_id,
        chat_username: Some(username.to_string()),
        chat_title: title.to_string(),
        kind: kind.to_string(),
        origin: "user_submit".to_string(),
        submitted_by: 7100001,
        member_count: members,
        bot_admin: true,
        flow_status: flow_status.to_string(),
        tier: tier.to_string(),
        tier_since: if tier.is_empty() { None } else { Some(now - chrono::Duration::hours(hours_ago)) },
        review_note: String::new(),
        reviewed_by: None,
        reviewed_at: None,
        created_at: Some(now - chrono::Duration::hours(hours_ago)),
        updated_at: Some(now),
        source_bot_username: "sousou_bot".to_string(),
        ai_result: serde_json::json!({}),
        human_result: serde_json::json!({}),
        snapshot: serde_json::json!({}),
    };
    let rows = vec![
        make(1, 1002, "rust_zh_group", "Rust 高性能后端与搜索引擎技术群", "group", 21_500, "pending_rating", "", 30),
        make(2, 2001, "hd_cinema_archive", "蓝光原盘中字正片直出库 4K", "channel", 128_000, "approved", "G", 10),
        make(3, 2003, "repost_clone_mirror", "搬运号镜像影院", "channel", 9_400, "pending_review", "", 2),
        make(4, 1999, "web3_alpha_vip888", "Web3 链上阿尔法研究院【官方客服带单VIP】", "channel", 89_000, "approved", "F", 96),
        make(5, 2002, "vip_bait_spammer", "每日热门资源预览馆", "channel", 35_000, "rejected", "", 120),
    ];
    // Demo fixtures: give the rejected / held rows an AI screening payload so the 标记 column
    // shows the real refusal reasons (gambling / minor risk) exactly as production rows do.
    let mut rows = rows;
    for r in rows.iter_mut() {
        match r.chat_id {
            2002 => r.ai_result = serde_json::json!({ "verdict": "reject", "is_gambling": true, "minor_risk": "none" }),
            1002 => r.ai_result = serde_json::json!({ "verdict": "review", "is_gambling": false, "minor_risk": "possible" }),
            _ => {}
        }
    }
    // 初筛依据演示数据：首屏抓取（简介 / 样本帖）与规则门禁结论（snapshot.rule_gate），
    // 让抽屉里的「首屏抓取 / 规则门禁 / 样本帖」三张卡有真实内容可看。
    let chk = |key: &str, label: &str, value: &str, threshold: &str, hit: bool| {
        serde_json::json!({ "key": key, "label": label, "value": value, "threshold": threshold, "hit": hit })
    };
    for r in rows.iter_mut() {
        let (about, posts, rule): (&str, Vec<serde_json::Value>, Option<(&str, &str, &str, Vec<serde_json::Value>)>) = match r.chat_id {
            2002 => (
                "每日更新热门资源预览合集，进群看完整版",
                vec![
                    serde_json::json!({ "body": "🔥🔥🔥 同学聚会变成多人淫趴，资源太敏感，频道不能发，自行加群搜索观看吧", "views": 1200, "published_at": now - chrono::Duration::hours(5) }),
                    serde_json::json!({ "body": "今日更新 30 部，进群看完整版", "views": 880, "published_at": now - chrono::Duration::hours(9) }),
                ],
                Some(("reject", "gambling", "casino promotion (name/description score 6, 4/6 posts)", vec![
                    chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                    chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                    chk("gambling", "网赌推广", "6 分 · 2/2 帖", "≥3 分 或 ≥半数帖", true),
                ])),
            ),
            1002 => (
                "Rust 高性能后端与搜索引擎技术交流群，欢迎讨论",
                vec![
                    serde_json::json!({ "body": "求推荐 Rust 异步运行时，tokio 和 async-std 怎么选？", "views": 420, "published_at": now - chrono::Duration::hours(12) }),
                    serde_json::json!({ "body": "分享一篇 Tantivy 分词器实现笔记", "views": 310, "published_at": now - chrono::Duration::hours(20) }),
                ],
                Some(("accept", "", "规则通过，等待人工复核", vec![
                    chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                    chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                    chk("gambling", "网赌推广", "0 分 · 0/2 帖", "≥3 分 或 ≥半数帖", false),
                    chk("fraud", "诈骗 / 洗钱", "0 词 · 0/2 帖", "≥2 词 或 ≥半数帖", false),
                    chk("gray_industry", "灰产名称", "未命中", "名称含灰产词", false),
                    chk("name_block", "名称禁词", "未命中", "名称/简介命中禁词", false),
                    chk("language", "中文占比", "100%", "≥30%", false),
                    chk("age_review", "年龄模糊", "未命中", "年龄模糊词 + 性语境 → 转人工", false),
                ])),
            ),
            2003 => (
                "影视剪辑搬运合集，每日同步更新热门片段",
                vec![
                    serde_json::json!({ "body": "【搬运】经典港片片段混剪，三分钟看完", "views": 2100, "published_at": now - chrono::Duration::hours(4) }),
                    serde_json::json!({ "body": "今日热门剧集高能片段合集（持续更新）", "views": 1500, "published_at": now - chrono::Duration::hours(8) }),
                ],
                Some(("accept", "", "规则通过，未接入 AI，等待人工审核", vec![
                    chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                    chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                    chk("gambling", "网赌推广", "0 分 · 0/2 帖", "≥3 分 或 ≥半数帖", false),
                    chk("fraud", "诈骗 / 洗钱", "0 词 · 0/2 帖", "≥2 词 或 ≥半数帖", false),
                    chk("gray_industry", "灰产名称", "未命中", "名称含灰产词", false),
                    chk("name_block", "名称禁词", "未命中", "名称/简介命中禁词", false),
                    chk("pure_ad", "纯广告号", "未命中", "频道无帖且简介仅联系方式", false),
                    chk("language", "中文占比", "100%", "≥30%", false),
                    chk("age_review", "年龄模糊", "未命中", "年龄模糊词 + 性语境 → 转人工", false),
                ])),
            ),
            2001 => (
                "4K 蓝光原盘中字正片直出，每日更新",
                vec![
                    serde_json::json!({ "body": "超清 1080P 原盘压制中字无删减全片，点击直接在线播放", "views": 54000, "published_at": now - chrono::Duration::hours(3) }),
                ],
                Some(("accept", "", "", vec![
                    chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                    chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                    chk("gambling", "网赌推广", "0 分 · 0/1 帖", "≥3 分 或 ≥半数帖", false),
                    chk("fraud", "诈骗 / 洗钱", "0 词 · 0/1 帖", "≥2 词 或 ≥半数帖", false),
                    chk("gray_industry", "灰产名称", "未命中", "名称含灰产词", false),
                    chk("name_block", "名称禁词", "未命中", "名称/简介命中禁词", false),
                    chk("language", "中文占比", "100%", "≥30%", false),
                    chk("age_review", "年龄模糊", "未命中", "年龄模糊词 + 性语境 → 转人工", false),
                ])),
            ),
            _ => ("", vec![], None),
        };
        if !about.is_empty() {
            let mut snap = r.snapshot.as_object().cloned().unwrap_or_default();
            snap.insert("about".into(), serde_json::json!(about));
            snap.insert("sample_posts".into(), serde_json::json!(posts));
            snap.insert("online_count".into(), serde_json::json!(0));
            snap.insert("avg_views".into(), serde_json::json!(1200.0));
            snap.insert("captured_at".into(), serde_json::json!(now));
            if let Some((verdict, code, note, checks)) = rule {
                snap.insert("rule_gate".into(), serde_json::json!({
                    "verdict": verdict, "reason_code": code, "note": note, "checks": checks,
                }));
            }
            r.snapshot = serde_json::Value::Object(snap);
        }
    }
    *self.admission_reviews.write() = rows;
    for (chat_id, title, kind, caps) in [
        (
            1002_i64,
            "Rust 高性能后端与搜索引擎技术群",
            "group",
            serde_json::json!({ "group_search": true, "self_promo": true, "cross_promo": true, "boost": false, "ad_top": false }),
        ),
        (
            2001_i64,
            "蓝光原盘中字正片直出库 4K",
            "channel",
            serde_json::json!({ "group_search": true, "self_promo": false, "cross_promo": false, "boost": true, "ad_top": true }),
        ),
    ] {
        self.groups.insert(
            chat_id,
            GroupSettings {
                chat_id,
                chat_title: title.to_string(),
                chat_username: None,
                owner_tg_uid: 7100001,
                chat_type: kind.to_string(),
                trigger_mode: "prefix".to_string(),
                allow_public_index: true,
                bot_is_admin: true,
                capabilities: caps,
                ..Default::default()
            },
        );
    }
}
}
