use sousou_core::HotWindow;

use crate::context::CapabilityContext;

/// 分类关键词页正文数据（文本 + 关键词词表）；`sel = None` 表示未归类的“新热词”。
pub(crate) async fn discover_keyword_text(
    ctx: &dyn CapabilityContext,
    sel: Option<usize>,
) -> (String, Vec<String>) {
    // 与发现页分类网格使用同一分类顺序（网格取前 27 个），避免下标错位。
    let data = crate::queries::discover_categories(ctx.engine(), HotWindow::ThreeDays, 40).await;
    let categories = data.categories;
    let unmatched = data.unmatched;
    let mut words: Vec<String> = Vec::new();
    let text = match sel {
        None => {
            for (k, _) in &unmatched {
                words.push(k.clone());
            }
            for c in &categories {
                for (k, _) in &c.keywords {
                    if !words.contains(k) {
                        words.push(k.clone());
                    }
                }
            }
            "🔥 新热词\n\n尚未归入分类的搜索词：\n\n点击关键词即可搜索：".to_string()
        }
        Some(i) => {
            let Some(c) = categories.get(i) else {
                return (String::new(), Vec::new());
            };
            for (k, _) in &c.keywords {
                words.push(k.clone());
            }
            if words.is_empty() {
                format!(
                    "🧭 {} {}\n\n该分类暂无命中关键词。\n\n只有用户搜索并命中该分类内容后，关键词才会出现在这里。",
                    c.emoji, c.name
                )
            } else {
                format!(
                    "🧭 {} {}\n\n按触发次数排序的命中关键词：\n\n点击关键词即可搜索：",
                    c.emoji, c.name
                )
            }
        }
    };
    (text, words)
}


