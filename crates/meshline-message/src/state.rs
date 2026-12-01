// SPDX-License-Identifier: GPL-3.0-or-later
//! 三态消息状态机（规格「消息状态机」）。
//!
//! 状态恰好三个，运行在客户端本地：本地待上链 → 已上链待投递 → 已投递。推动它的事件也恰好
//! 两个，而且各自只能由一件事产生：
//!
//! - 「上链成功」只能是 [`LedgerCommit`]：它由账本端口返回凭证后在本 crate 内构造，没有别的
//!   构造入口，所以代码里不存在「没上链就进入已上链待投递」的路径。
//! - 「接收方确认接收」只能是 [`DeliveryConfirmation`]：它由解开一条投递确认报文得到，报文里
//!   只有消息编号。
//!
//! 没有已读状态、没有已读事件、没有「已读」这种里程碑：这套类型无法表达已读回执
//! （规格 C-SM-2、C-SM-3、B7）。

use std::fmt;

use crate::{error::MessageError, port::LedgerAnchor};

/// 一条消息在本端的可见状态。
///
/// 三个变体就是规格里的三个状态，顺序即推进方向。新增任何一个变体都要先改规格。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum MessageState {
    /// 刚在发送方设备创建，尚未写入分布式账本。
    LocalPendingChain,
    /// 已写入账本，正在经 P2P 或中继传输，等待接收方设备确认。
    OnChainPendingDelivery,
    /// 已到达全部接收方设备。不等于已读，也不产生任何阅读信息。
    Delivered,
}

impl MessageState {
    /// 全部状态，顺序即推进方向。
    pub const ALL: [Self; 3] = [
        Self::LocalPendingChain,
        Self::OnChainPendingDelivery,
        Self::Delivered,
    ];

    /// 是否已经走到终点。
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Delivered)
    }

    /// 施加一次里程碑。
    ///
    /// `pub(crate)`：外部只能通过 [`crate::MessageService`] 的两个事件入口推进状态，
    /// 而那两个入口各自要求一份只有真实外部事件才能产生的凭证。
    ///
    /// # Errors
    ///
    /// 里程碑与当前状态不匹配时返回 [`MessageError::InvalidTransition`]：不能跳过
    /// 「已上链待投递」，也不能回退。
    pub(crate) fn advance(self, milestone: Milestone) -> Result<Self, MessageError> {
        let next = match (self, milestone) {
            (Self::LocalPendingChain, Milestone::ChainAccepted) => Self::OnChainPendingDelivery,
            (Self::OnChainPendingDelivery, Milestone::ReceiverConfirmed) => Self::Delivered,
            _ => {
                return Err(MessageError::InvalidTransition {
                    from: self,
                    milestone,
                });
            }
        };
        Ok(next)
    }
}

impl fmt::Display for MessageState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 穷尽匹配、没有通配分支：新增第四个状态会在这里编译失败。
        let label = match self {
            Self::LocalPendingChain => "local-pending-chain",
            Self::OnChainPendingDelivery => "on-chain-pending-delivery",
            Self::Delivered => "delivered",
        };
        f.write_str(label)
    }
}

/// 推动状态机的事件。恰好两个，对应规格写死的两次触发。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Milestone {
    /// 消息被写入分布式账本。
    ChainAccepted,
    /// 接收方设备确认收到。只表示到达，不表示已读。
    ReceiverConfirmed,
}

impl fmt::Display for Milestone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::ChainAccepted => "chain-accepted",
            Self::ReceiverConfirmed => "receiver-confirmed",
        };
        f.write_str(label)
    }
}

/// 「账本接受了这条消息」这一事实的凭证。
///
/// 只有本 crate 在账本端口返回了 [`LedgerAnchor`] 之后才构造得出。
#[derive(Debug)]
pub struct LedgerCommit {
    anchor: LedgerAnchor,
}

impl LedgerCommit {
    pub(crate) const fn new(anchor: LedgerAnchor) -> Self {
        Self { anchor }
    }

    /// 账本给出的高度。
    #[must_use]
    pub const fn height(&self) -> u64 {
        self.anchor.height
    }
}

/// 「接收方设备确认收到」这一事实的凭证。
///
/// 只有解开一条投递确认报文之后才构造得出；里面的消息编号就是报文的全部内容，
/// 所以它没法携带任何阅读信息。
#[derive(Debug)]
pub struct DeliveryConfirmation {
    id: meshline_core::MessageId,
    device: meshline_core::DeviceId,
}

impl DeliveryConfirmation {
    pub(crate) const fn new(id: meshline_core::MessageId, device: meshline_core::DeviceId) -> Self {
        Self { id, device }
    }

    /// 被确认的消息编号。
    #[must_use]
    pub const fn message(&self) -> meshline_core::MessageId {
        self.id
    }

    /// 做出确认的接收方设备。
    #[must_use]
    pub const fn device(&self) -> meshline_core::DeviceId {
        self.device
    }
}
