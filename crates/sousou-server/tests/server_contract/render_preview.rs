//! Prints rendered bot pages for visual review: `cargo test --test render_preview -- --nocapture`.
use sousou_bot::result_views::search::{render_search_page, PageContext};
use sousou_core::*;
use sousou_index::{seed::seed_demo_ecosystem, SearchEngine};
use sousou_storage::MemoryStorage;
use std::sync::Arc;

#[tokio::test]
async fn print_rendered_pages() {
    let engine = SearchEngine::new_in_memory(Arc::new(MemoryStorage::new())).await.unwrap();
    seed_demo_ecosystem(&engine).await.unwrap();
    for (q, page_size) in [("ssni888", 3), ("Web3 链上阿尔法", 8), ("完全不存在的词", 8)] {
        let req = SearchRequest { raw_query: q.into(), page_size, bot_profile: BotProfileMode::FullAccess, ..Default::default() };
        let resp = engine.search(req.clone()).await.unwrap();
        let page = render_search_page(&resp, &req, "abc123", Some("sousou_vip_bot"), None, PageContext::Private);
        println!("===== {q} =====\n{}", page.body);
        for row in page.rows {
            println!("[ {} ]", row.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" | "));
        }
        println!();
    }
}


