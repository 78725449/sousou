//! 广告下单/编辑的**渲染**辅助（docs/command-subject-contract.md §11 步骤 6 前清理）。
//!
//! 旧模型里本文件还装着「多步会话状态机」（`ActionAdFlowState` + `PendingActionSession`
//! 的存/取 + `ActionPrompt` 构造 + 确认页渲染）。输入步搬到 flow 的 `Ask` / `Choose`
//! 之后（§13：会话只走 Session），这些状态机 helper 全部删除；
//! 只剩 `render_ad_order_page`（把订单行渲染成页面，纯读 + 构造 `PageView`）。

use sousou_core::view::PageView;

use crate::actions::ActionEnv;

pub(super) async fn render_ad_order_page(env: &ActionEnv<'_>, order_id: i64) -> Option<PageView> {
    let order = env.ctx.storage().get_ad_order(order_id).await.ok().flatten()?;
    if order.owner_tg_uid != env.uid {
        return None;
    }
    let wallet = env.ctx.storage().get_wallet(env.uid).await.unwrap_or_default();
    crate::result_views::ads::ad_order_view(order, wallet.ad_balance_cents)
}
