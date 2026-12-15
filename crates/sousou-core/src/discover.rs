//! 发现领域：热搜词的聚类视图。
//!
//! 链路：`search_logs`（按次计数） → 热搜池（时间窗聚合） → 领域聚类。
//! 领域不是搜索前的固定分类，而是对已经产生的热搜词做归类：
//! 命中领域词表的词归入该领域，未命中的词进入「新热词」桶，等待后续收敛。

#[derive(Clone, Copy, Debug)]
pub struct DiscoverDomain {
    pub emoji: &'static str,
    pub name: &'static str,
    pub keywords: &'static [&'static str],
}

pub const DISCOVER_DOMAINS: &[DiscoverDomain] = &[
    DiscoverDomain { emoji: "🔍", name: "同城交友", keywords: &["同城交友", "同城群", "附近交友", "交友群", "同城约"] },
    DiscoverDomain { emoji: "🔞", name: "成人内容", keywords: &["成人内容", "18+", "成人视频", "福利资源", "成人频道"] },
    DiscoverDomain { emoji: "🧩", name: "兴趣社区", keywords: &["兴趣社区", "兴趣群", "爱好者", "同好", "交流群"] },
    DiscoverDomain { emoji: "🍉", name: "新闻吃瓜", keywords: &["新闻吃瓜", "吃瓜", "爆料", "热搜", "资讯"] },
    DiscoverDomain { emoji: "🎵", name: "音乐分享", keywords: &["音乐分享", "无损音乐", "音乐", "歌单", "MV"] },
    DiscoverDomain { emoji: "🎬", name: "影视资源", keywords: &["影视资源", "高清电影", "电影", "电视剧", "中字"] },
    DiscoverDomain { emoji: "₿", name: "币圈区块链", keywords: &["币圈区块链", "Web3", "比特币", "以太坊", "链上"] },
    DiscoverDomain { emoji: "💻", name: "编程开发", keywords: &["编程开发", "Rust", "Python", "编程", "开源"] },
    DiscoverDomain { emoji: "📌", name: "招聘求职", keywords: &["招聘求职", "招聘", "求职", "兼职", "远程工作"] },
    DiscoverDomain { emoji: "🎮", name: "游戏娱乐", keywords: &["游戏娱乐", "游戏", "手游", "Steam", "开黑"] },
    DiscoverDomain { emoji: "🌐", name: "科学上网", keywords: &["科学上网", "节点", "代理", "机场", "VPN"] },
    DiscoverDomain { emoji: "🚀", name: "科技前沿", keywords: &["科技前沿", "AI", "科技", "数码", "前沿"] },
    DiscoverDomain { emoji: "💰", name: "金融投资", keywords: &["金融投资", "股票", "外汇", "投资", "量化"] },
    DiscoverDomain { emoji: "✨", name: "二次元动漫", keywords: &["二次元动漫", "二次元", "动漫", "番剧", "漫画"] },
    DiscoverDomain { emoji: "📖", name: "小说阅读", keywords: &["小说阅读", "小说", "网文", "言情", "玄幻"] },
    DiscoverDomain { emoji: "📺", name: "主播直播", keywords: &["主播直播", "直播", "主播", "才艺", "PK"] },
    DiscoverDomain { emoji: "🤖", name: "人工智能", keywords: &["人工智能", "AI", "大模型", "ChatGPT", "DeepSeek"] },
    DiscoverDomain { emoji: "🏛️", name: "政治时事", keywords: &["政治时事", "时事", "国际", "评论", "新闻"] },
    DiscoverDomain { emoji: "🛍️", name: "电商好物", keywords: &["电商好物", "电商", "优惠", "好物", "折扣"] },
    DiscoverDomain { emoji: "🧰", name: "软件工具", keywords: &["软件工具", "软件", "工具", "插件", "开源软件"] },
    DiscoverDomain { emoji: "🎓", name: "教育学习", keywords: &["教育学习", "学习", "课程", "考研", "英语"] },
    DiscoverDomain { emoji: "🏃", name: "健康运动", keywords: &["健康运动", "健身", "跑步", "运动", "养生"] },
    DiscoverDomain { emoji: "🍜", name: "美食旅行", keywords: &["美食旅行", "美食", "旅行", "探店", "攻略"] },
    DiscoverDomain { emoji: "🎨", name: "设计创意", keywords: &["设计创意", "设计", "创意", "UI", "PS"] },
    DiscoverDomain { emoji: "❤️", name: "情感交流", keywords: &["情感交流", "情感", "恋爱", "树洞", "倾诉"] },
    DiscoverDomain { emoji: "📦", name: "资源分享", keywords: &["资源分享", "资源", "网盘", "合集", "分享"] },
    DiscoverDomain { emoji: "🤖", name: "机器人", keywords: &["机器人", "Bot", "TG机器人", "自动化", "脚本"] },
];

#[derive(Clone, Debug)]
pub struct DomainCluster {
    pub emoji: &'static str,
    pub name: &'static str,
    pub total: i64,
    pub hot: Vec<(String, i64)>,
}

fn keyword_matches(domain_kw: &str, hot_kw: &str) -> bool {
    let d = domain_kw.to_lowercase();
    let h = hot_kw.to_lowercase();
    if d.is_empty() || h.is_empty() {
        return false;
    }
    if d == h {
        return true;
    }
    let d_len = d.chars().count();
    let h_len = h.chars().count();
    (d_len >= 2 && h.contains(&d)) || (h_len >= 2 && d.contains(&h))
}

/// 把热搜池聚类到领域：先到先得（领域顺序即优先级），领域按热度总量降序。
/// 返回 `(领域簇, 未归类的新热词)`；新热词保持原热度顺序。
pub fn cluster_hot_keywords(
    hot: &[(String, i64)],
    per_domain: usize,
) -> (Vec<DomainCluster>, Vec<(String, i64)>) {
    let per_domain = per_domain.max(1);
    let mut buckets: Vec<Vec<(String, i64)>> = vec![Vec::new(); DISCOVER_DOMAINS.len()];
    let mut unmatched: Vec<(String, i64)> = Vec::new();
    for (kw, count) in hot {
        let mut placed = false;
        for (i, domain) in DISCOVER_DOMAINS.iter().enumerate() {
            if domain.keywords.iter().any(|dk| keyword_matches(dk, kw)) {
                buckets[i].push((kw.clone(), *count));
                placed = true;
                break;
            }
        }
        if !placed {
            unmatched.push((kw.clone(), *count));
        }
    }
    let clusters: Vec<DomainCluster> = DISCOVER_DOMAINS
        .iter()
        .zip(buckets.into_iter())
        .map(|(d, mut hot)| {
            let total: i64 = hot.iter().map(|(_, c)| *c).sum();
            hot.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            hot.truncate(per_domain);
            DomainCluster { emoji: d.emoji, name: d.name, total, hot }
        })
        .collect();
    // 领域列是人工编排的固定顺序，热度只影响领域内的词序，绝不重排领域。
    (clusters, unmatched)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_words_are_clustered_into_domains() {
        let hot = vec![
            ("电影".to_string(), 9),
            ("高清电影".to_string(), 7),
            ("比特币".to_string(), 3),
            ("完全未知词".to_string(), 5),
        ];
        let (clusters, unmatched) = cluster_hot_keywords(&hot, 3);
        let film = clusters.iter().find(|c| c.name == "影视资源").unwrap();
        assert_eq!(film.total, 16);
        assert_eq!(film.hot.first().map(|(k, _)| k.as_str()), Some("电影"));
        let coin = clusters.iter().find(|c| c.name == "币圈区块链").unwrap();
        assert_eq!(coin.total, 3);
        assert_eq!(unmatched, vec![("完全未知词".to_string(), 5)]);
        // 领域列保持编排顺序：同城交友恒为第一，热度不会重排领域。
        assert_eq!(clusters.first().map(|c| c.name), Some("同城交友"));
        let film_idx = clusters.iter().position(|c| c.name == "影视资源").unwrap();
        let coin_idx = clusters.iter().position(|c| c.name == "币圈区块链").unwrap();
        assert!(film_idx < coin_idx);
    }

    #[test]
    fn unmatched_hot_words_stay_in_original_order() {
        let hot = vec![
            ("新词A".to_string(), 2),
            ("新词B".to_string(), 8),
        ];
        let (_, unmatched) = cluster_hot_keywords(&hot, 5);
        assert_eq!(unmatched.len(), 2);
        assert_eq!(unmatched[0].0, "新词A");
    }
}
