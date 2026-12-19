//! 发现页分类：频道/群组内容的分类与命中关键词视图。
//!
//! 分类由 `hot_categories` 管理；频道/群组及其内容的分类归属由收录/采集时的分类算法决定。
//! 搜索发生后，系统只能观察到「哪些搜索关键词命中了哪个分类的内容」：
//! 分类页只展示实际命中该分类的关键词，并按时间窗内搜索次数降序排列；不做词表匹配兜底。

#[derive(Clone, Copy, Debug)]
pub struct BuiltinCategory {
    pub emoji: &'static str,
    pub name: &'static str,
}

/// 仅用于内存演示与单元测试的初始分类（名称/图标），不携带关键词词表。
pub const BUILTIN_CATEGORIES: &[BuiltinCategory] = &[
    BuiltinCategory { emoji: "🔍", name: "同城交友" },
    BuiltinCategory { emoji: "🔞", name: "成人内容" },
    BuiltinCategory { emoji: "🧩", name: "兴趣社区" },
    BuiltinCategory { emoji: "🍉", name: "新闻吃瓜" },
    BuiltinCategory { emoji: "🎵", name: "音乐分享" },
    BuiltinCategory { emoji: "🎬", name: "影视资源" },
    BuiltinCategory { emoji: "₿", name: "币圈区块链" },
    BuiltinCategory { emoji: "💻", name: "编程开发" },
    BuiltinCategory { emoji: "📌", name: "招聘求职" },
    BuiltinCategory { emoji: "🎮", name: "游戏娱乐" },
    BuiltinCategory { emoji: "🌐", name: "科学上网" },
    BuiltinCategory { emoji: "🚀", name: "科技前沿" },
    BuiltinCategory { emoji: "💰", name: "金融投资" },
    BuiltinCategory { emoji: "✨", name: "二次元动漫" },
    BuiltinCategory { emoji: "📖", name: "小说阅读" },
    BuiltinCategory { emoji: "📺", name: "主播直播" },
    BuiltinCategory { emoji: "🤖", name: "人工智能" },
    BuiltinCategory { emoji: "🏛️", name: "政治时事" },
    BuiltinCategory { emoji: "🛍️", name: "电商好物" },
    BuiltinCategory { emoji: "🧰", name: "软件工具" },
    BuiltinCategory { emoji: "🎓", name: "教育学习" },
    BuiltinCategory { emoji: "🏃", name: "健康运动" },
    BuiltinCategory { emoji: "🍜", name: "美食旅行" },
    BuiltinCategory { emoji: "🎨", name: "设计创意" },
    BuiltinCategory { emoji: "❤️", name: "情感交流" },
    BuiltinCategory { emoji: "📦", name: "资源分享" },
    BuiltinCategory { emoji: "🤖", name: "机器人" },
];

/// 运行时可配置的分类定义（只来自 `hot_categories` 表；不使用内置兜底）。
#[derive(Clone, Debug, Default)]
pub struct CategorySpec {
    pub emoji: String,
    pub name: String,
}

/// 关键词的命中分类规则（来自 `hot_keyword_meta`）。
#[derive(Clone, Debug, Default)]
pub struct CategoryRule {
    pub keyword: String,
    pub category_index: Option<usize>,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct CategoryCluster {
    pub emoji: String,
    pub name: String,
    pub total: i64,
    /// 命中该分类内容的实际搜索关键词，按时间窗搜索次数降序。
    pub keywords: Vec<(String, i64)>,
}

/// 内置分类仅用于内存演示数据与单元测试；生产运行时分类来自数据库。
pub fn builtin_category_specs() -> Vec<CategorySpec> {
    BUILTIN_CATEGORIES
        .iter()
        .map(|c| CategorySpec {
            emoji: c.emoji.to_string(),
            name: c.name.to_string(),
        })
        .collect()
}

/// 按命中分类聚合搜索关键词：
/// - 只使用 `hot_keyword_meta.category_id`（由搜索命中结果所属分类写入）；
/// - 停用关键词跳过；未命中分类的关键词进入「新热词」桶；
/// - 分类顺序保持人工编排，分类内关键词严格按搜索次数降序。
pub fn cluster_by_category(
    hot: &[(String, i64)],
    categories: &[CategorySpec],
    rules: &[CategoryRule],
    per_category: usize,
) -> (Vec<CategoryCluster>, Vec<(String, i64)>) {
    let per_category = per_category.max(1);
    let mut rule_map: std::collections::HashMap<String, &CategoryRule> =
        std::collections::HashMap::new();
    for r in rules {
        rule_map.insert(r.keyword.to_lowercase(), r);
    }
    let mut buckets: Vec<Vec<(String, i64)>> = vec![Vec::new(); categories.len()];
    let mut unmatched: Vec<(String, i64)> = Vec::new();
    for (kw, count) in hot {
        let lower = kw.to_lowercase();
        if let Some(rule) = rule_map.get(&lower) {
            if !rule.enabled {
                continue;
            }
            if let Some(i) = rule
                .category_index
                .filter(|i| *i < categories.len())
            {
                buckets[i].push((kw.clone(), *count));
                continue;
            }
        }
        unmatched.push((kw.clone(), *count));
    }
    let clusters = categories
        .iter()
        .zip(buckets)
        .map(|(spec, mut words)| {
            words.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
            });
            let total: i64 = words.iter().map(|(_, c)| (*c).max(0)).sum();
            words.truncate(per_category);
            CategoryCluster {
                emoji: spec.emoji.clone(),
                name: spec.name.clone(),
                total,
                keywords: words,
            }
        })
        .collect();
    (clusters, unmatched)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(keyword: &str, category_index: Option<usize>, enabled: bool) -> CategoryRule {
        CategoryRule {
            keyword: keyword.to_string(),
            category_index,
            enabled,
        }
    }

    #[test]
    fn category_keywords_only_come_from_hit_mappings_and_sort_by_count() {
        let categories = vec![
            CategorySpec { emoji: "🎬".into(), name: "影视资源".into() },
            CategorySpec { emoji: "🎵".into(), name: "音乐分享".into() },
        ];
        let hot = vec![
            ("电影".to_string(), 5),
            ("高清电影".to_string(), 9),
            ("偶尔看".to_string(), 2),
            ("完全未知词".to_string(), 7),
        ];
        let rules = vec![
            rule("电影", Some(0), true),
            rule("高清电影", Some(0), true),
            rule("偶尔看", Some(0), true),
        ];
        let (clusters, unmatched) = cluster_by_category(&hot, &categories, &rules, 2);
        let film = &clusters[0];
        assert_eq!(film.total, 16);
        assert_eq!(
            film.keywords,
            vec![("高清电影".to_string(), 9), ("电影".to_string(), 5)]
        );
        assert!(clusters[1].keywords.is_empty());
        // 未命中分类的词不会因为分类名称/词面相似而被猜测归类。
        assert_eq!(unmatched, vec![("完全未知词".to_string(), 7)]);
    }

    #[test]
    fn disabled_keyword_is_skipped_and_category_order_is_preserved() {
        let categories = vec![
            CategorySpec { emoji: "🎬".into(), name: "影视资源".into() },
            CategorySpec { emoji: "🎵".into(), name: "音乐分享".into() },
        ];
        let hot = vec![
            ("电影".to_string(), 1),
            ("音乐".to_string(), 9),
            ("禁用词".to_string(), 10),
        ];
        let rules = vec![
            rule("电影", Some(0), true),
            rule("音乐", Some(1), true),
            rule("禁用词", Some(1), false),
        ];
        let (clusters, unmatched) = cluster_by_category(&hot, &categories, &rules, 8);
        assert_eq!(clusters[0].name, "影视资源");
        assert_eq!(clusters[1].name, "音乐分享");
        assert_eq!(clusters[0].keywords, vec![("电影".to_string(), 1)]);
        assert_eq!(clusters[1].keywords, vec![("音乐".to_string(), 9)]);
        assert!(unmatched.is_empty());
    }

    #[test]
    fn builtin_categories_are_seed_names_without_keyword_lists() {
        let specs = builtin_category_specs();
        assert_eq!(specs.len(), 27);
        assert_eq!(specs[0].name, "同城交友");
    }
}
