// SPDX-License-Identifier: GPL-3.0-or-later
//! 跨通道的对端地址（规格「传输层」：上层只认统一的通道接口）。
//!
//! 上层拿到的永远是一个 [`NodeId`] 加一段**通道自有的**端点字节。端点字节由通道实现编码与
//! 解码，上层不得解释它；互联网通道放的是 multiaddr 的线上编码，本地链路放的是各自的局域网
//! 标识。这样上层代码里不会出现 libp2p、蓝牙或 LoRa 的类型。

use meshline_core::NodeId;

/// 通道自有的端点字节。
///
/// 只有产生它的通道实现有资格解释这段字节。上层的职责是原样保存与传递。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Endpoint(Vec<u8>);

impl Endpoint {
    /// 包装一段通道自有字节。
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// 借出原始字节。
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// 一个对端的地址。
///
/// `endpoint` 为空表示「只知道是谁，还不知道怎么连」——交给具体通道去发现或推断；互联网通道
/// 对这种情况会报 [`crate::ChannelError::PeerUnreachable`]，本地链路可以用它做范围广播。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PeerAddr {
    /// 对端在网内的稳定标识。
    pub node: NodeId,
    /// 通道自有的端点字节。
    pub endpoint: Option<Endpoint>,
}

impl PeerAddr {
    /// 只知道对端是谁。
    #[must_use]
    pub const fn by_node(node: NodeId) -> Self {
        Self {
            node,
            endpoint: None,
        }
    }

    /// 已知对端是谁、以及它在这条通道上的端点。
    #[must_use]
    pub fn resolved(node: NodeId, endpoint: Endpoint) -> Self {
        Self {
            node,
            endpoint: Some(endpoint),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_bytes_are_opaque_and_verbatim() {
        let node = NodeId::from_bytes([7; NodeId::LEN]);
        let addr = PeerAddr::resolved(node, Endpoint::new(vec![0xff, 0x00, 0x13]));
        assert_eq!(addr.node, node);
        assert_eq!(
            addr.endpoint.as_ref().map(Endpoint::as_bytes),
            Some(&[0xff, 0x00, 0x13][..])
        );
    }

    #[test]
    fn node_only_address_carries_no_endpoint() {
        let node = NodeId::from_bytes([8; NodeId::LEN]);
        assert!(PeerAddr::by_node(node).endpoint.is_none());
    }
}
