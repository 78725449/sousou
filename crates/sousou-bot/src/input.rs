//! 统一输入态（PendingInput）：所有“等待用户下一条消息”的会话只走这里。
//! 取代散装的 `recharge_prompts` map；新增充值、收录、举报等输入流程时，
//! 只需新增 `InputKind` 与对应处理器，不再各自维护 DashMap。

use dashmap::DashMap;
use std::time::{Duration, Instant};

/// 输入态有效期：10 分钟。
pub const INPUT_TTL: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    RechargeAmount,
    SubmitTarget,
    ReportTarget,
    WithdrawRequest,
    /// 系统级 BOT「克隆机器人」流程：等待用户发送 @BotFather Token。
    CloneBotToken,
    /// 营销中心广告下单向导：逐字段填写标题/链接/关键词/目标/文案。
    AdOrderDraft,
}

#[derive(Debug, Clone, Copy)]
pub struct PendingInput {
    pub kind: InputKind,
    pub chat_id: i64,
    pub prompt_id: i32,
    pub created_at: Instant,
}

impl PendingInput {
    pub fn new(kind: InputKind, chat_id: i64, prompt_id: i32) -> Self {
        Self { kind, chat_id, prompt_id, created_at: Instant::now() }
    }

    pub fn is_expired(&self, ttl: Duration) -> bool {
        self.created_at.elapsed() > ttl
    }
}

#[derive(Default)]
pub struct PendingInputs {
    inner: DashMap<i64, PendingInput>,
}

impl PendingInputs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, user_id: i64, input: PendingInput) {
        self.inner.insert(user_id, input);
    }

    pub fn get(&self, user_id: i64) -> Option<PendingInput> {
        self.inner.get(&user_id).map(|entry| *entry)
    }

    pub fn take(&self, user_id: i64) -> Option<PendingInput> {
        self.inner.remove(&user_id).map(|(_, input)| input)
    }

    pub fn remove(&self, user_id: i64) {
        self.inner.remove(&user_id);
    }

    /// 清理已过期的输入态，避免长期运行后 map 膨胀。
    pub fn prune(&self, ttl: Duration) {
        self.inner.retain(|_, input| !input.is_expired(ttl));
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_input_round_trip_and_expiry() {
        let inputs = PendingInputs::new();
        assert!(inputs.is_empty());
        inputs.set(
            42,
            PendingInput::new(InputKind::RechargeAmount, 42, 777),
        );
        assert_eq!(inputs.get(42).map(|i| i.prompt_id), Some(777));
        assert_eq!(inputs.take(42).map(|i| i.kind), Some(InputKind::RechargeAmount));
        assert!(inputs.get(42).is_none());

        // 零 TTL 立即过期，prune 后应被移除。
        inputs.set(7, PendingInput::new(InputKind::SubmitTarget, 7, 8));
        inputs.prune(Duration::from_secs(0));
        assert!(inputs.get(7).is_none());
    }

    #[test]
    fn all_input_kinds_are_distinct() {
        let kinds = [
            InputKind::RechargeAmount,
            InputKind::SubmitTarget,
            InputKind::ReportTarget,
            InputKind::WithdrawRequest,
            InputKind::CloneBotToken,
            InputKind::AdOrderDraft,
        ];
        for (i, a) in kinds.iter().enumerate() {
            for b in &kinds[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }
}
