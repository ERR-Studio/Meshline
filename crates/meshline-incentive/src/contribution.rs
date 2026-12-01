// SPDX-License-Identifier: GPL-3.0-or-later
//! 可计费贡献（规格「5. 激励层」）。
//!
//! 消息服务与存储服务只上报用量或贡献事件，不内置账本；转发路径同样上报，与存储并列计费。
//! 费率与防刷核验不在本模块，见规格 §9 第 1 项与第 6 项。

use meshline_core::NodeId;

use crate::IncentiveError;

/// 节点可以提供的贡献类型。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ContributionKind {
    /// 托管：替他人保管已分片的内容。
    Hosting,
    /// 转发：为他人中继报文。
    Relay,
    /// 存储：存放对象所需的分片集合。
    Storage,
}

impl ContributionKind {
    /// 全部贡献类型，便于遍历与断言。
    pub const ALL: [Self; 3] = [Self::Hosting, Self::Relay, Self::Storage];

    /// 该贡献类型是否可获得回报。
    ///
    /// 三种都返回 `true`：规格明确要求转发与存储并列计费，纯转发节点也能获得回报，因此这里
    /// 没有「只有存储才赚钱」的分支。
    #[must_use]
    pub const fn is_payable(self) -> bool {
        match self {
            Self::Hosting | Self::Relay | Self::Storage => true,
        }
    }
}

/// 一次贡献或用量事实。
///
/// 只有可核验的用量才进入这里；金额由链侧规则换算，本类型不带价格，以免把未定政策写进代码。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContributionEvent {
    /// 贡献类型。
    pub kind: ContributionKind,
    /// 做出贡献的节点。
    pub node: NodeId,
    /// 用量单位，含义随贡献类型而定（字节、报文数等），由 ADR 定稿。
    pub units: u64,
}

impl ContributionEvent {
    /// 构造一条贡献事件。
    #[must_use]
    pub const fn new(kind: ContributionKind, node: NodeId, units: u64) -> Self {
        Self { kind, node, units }
    }

    /// 该事件是否应产生回报。
    #[must_use]
    pub const fn is_payable(&self) -> bool {
        self.kind.is_payable()
    }
}

/// 服务向激励层上报贡献的接缝。
///
/// 消息服务与存储服务各持有一个实现，代替内置账本（规格 §3、§7）。上报内容不得包含通信关系
/// 图谱，须与规格 §6 的元数据保护相容。
pub trait ContributionSink: Send + Sync {
    /// 上报一次贡献。
    ///
    /// # Errors
    ///
    /// 链客户端不可达或拒绝该事件时返回错误。
    fn report(&self, event: ContributionEvent) -> Result<(), IncentiveError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> NodeId {
        NodeId::from_bytes([7; NodeId::LEN])
    }

    #[test]
    fn relay_and_storage_are_payable_side_by_side() {
        assert_eq!(ContributionKind::ALL.len(), 3);
        for kind in ContributionKind::ALL {
            assert!(kind.is_payable(), "{kind:?} must earn");
        }
    }

    #[test]
    fn a_relay_only_node_still_earns() {
        let event = ContributionEvent::new(ContributionKind::Relay, node(), 42);
        assert!(event.is_payable());
        assert_eq!(event.units, 42);
    }

    #[test]
    fn a_storage_only_node_still_earns() {
        let event = ContributionEvent::new(ContributionKind::Storage, node(), 1024);
        assert!(event.is_payable());
    }
}
