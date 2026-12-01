// SPDX-License-Identifier: GPL-3.0-or-later
//! `meshline-incentive` 的失败原因。

/// 贡献上报与上链可能产生的错误。
#[derive(Debug, thiserror::Error)]
pub enum IncentiveError {
    /// 链客户端或核验逻辑拒绝该事件。
    #[error("contribution rejected: {reason}")]
    Rejected {
        /// 拒绝原因，只能是静态描述，不得包含通信关系字段。
        reason: &'static str,
    },
    /// The local 72-hour window for this receipt has already closed, so the chain would refuse it
    /// anyway (ADR-0002 §5).
    #[error("receipt window closed: the chain would refuse a receipt this old")]
    ReceiptWindowClosed,
    /// 链客户端尚未接线。
    #[error("chain client is not wired up yet: pending {pending}")]
    NotImplemented {
        /// 欠账的决策来源，例如 `spec §9 item 7`。
        pending: &'static str,
    },
}
