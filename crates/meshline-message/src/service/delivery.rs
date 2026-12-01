// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条待交给传输层的封好报文（消息本体与投递确认都走它）。

use meshline_core::{DeviceId, NodeId};

use crate::port::SealedBytes;

/// 一条待交给传输层的封好报文。
#[derive(Clone, Debug)]
pub struct Delivery {
    to: DeviceId,
    to_node: NodeId,
    bytes: SealedBytes,
}

impl Delivery {
    pub(crate) const fn new(to: DeviceId, to_node: NodeId, bytes: SealedBytes) -> Self {
        Self { to, to_node, bytes }
    }

    /// 收件设备。
    #[must_use]
    pub const fn to(&self) -> DeviceId {
        self.to
    }

    /// 要送去哪个端点。
    #[must_use]
    pub const fn to_node(&self) -> NodeId {
        self.to_node
    }

    /// 封好的字节——投递确认同样先封装再上路。
    #[must_use]
    pub const fn bytes(&self) -> &SealedBytes {
        &self.bytes
    }
}
