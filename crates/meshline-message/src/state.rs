//! 三态消息状态机（规格「消息状态机」）。
//!
//! 状态只有三个，运行在客户端本地，不依赖中心服务器：本地待上链 → 已上链待投递 → 已投递。
//! 触发条件只有「上链成功」与「接收方确认接收」。没有已读状态，也没有「对方已读」这种触发，
//! 因此这套类型无法表达已读回执。

use std::fmt;

use crate::MessageError;

/// 一条消息在发送端的本地状态。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum MessageState {
    /// 刚在发送方设备创建，尚未写入分布式账本。
    LocalPendingChain,
    /// 已写入账本，正在经 P2P 或中继传输。
    OnChainPendingDelivery,
    /// 已到达接收方设备。不等于已读。
    Delivered,
}

impl MessageState {
    /// 全部状态，用于遍历与不变量断言。
    pub const ALL: [Self; 3] = [
        Self::LocalPendingChain,
        Self::OnChainPendingDelivery,
        Self::Delivered,
    ];

    /// 能否从当前状态出发继续推进。
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Delivered)
    }

    /// 施加一次里程碑，得到下一个状态。
    ///
    /// # Errors
    ///
    /// 里程碑与当前状态不匹配时返回 [`MessageError::InvalidTransition`]。状态只能向前推进一次，
    /// 不能跳过「已上链待投递」，也不能回退。
    pub fn advance(self, milestone: Milestone) -> Result<Self, MessageError> {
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
        let label = match self {
            Self::LocalPendingChain => "local-pending-chain",
            Self::OnChainPendingDelivery => "on-chain-pending-delivery",
            Self::Delivered => "delivered",
        };
        f.write_str(label)
    }
}

/// 推动状态机的事件。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_happy_path_is_exactly_three_states() {
        let created = MessageState::ALL[0];
        let chained = created.advance(Milestone::ChainAccepted).expect("chain");
        assert_eq!(chained, MessageState::OnChainPendingDelivery);
        let delivered = chained
            .advance(Milestone::ReceiverConfirmed)
            .expect("deliver");
        assert_eq!(delivered, MessageState::Delivered);
        assert!(delivered.is_terminal());
        assert!(!created.is_terminal());
    }

    #[test]
    fn steps_cannot_be_skipped_or_replayed() {
        let created = MessageState::LocalPendingChain;
        assert!(matches!(
            created.advance(Milestone::ReceiverConfirmed),
            Err(MessageError::InvalidTransition { .. })
        ));
        let delivered = MessageState::Delivered;
        for milestone in [Milestone::ChainAccepted, Milestone::ReceiverConfirmed] {
            assert!(delivered.advance(milestone).is_err());
        }
    }

    #[test]
    fn there_is_no_read_state() {
        let names: Vec<_> = MessageState::ALL.iter().map(ToString::to_string).collect();
        assert_eq!(
            names,
            vec![
                "local-pending-chain",
                "on-chain-pending-delivery",
                "delivered"
            ]
        );
        assert!(!names.iter().any(|name| name.contains("read")));
    }
}
