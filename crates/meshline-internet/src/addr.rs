// SPDX-License-Identifier: GPL-3.0-or-later
//! 端点字节的编码与判定（规格「传输层」：上层只保存通道自有的地址字节）。

use libp2p::Multiaddr;

use crate::state::is_relayed;

/// 把一个 multiaddr 编码成通道自有的端点字节，交给上层保存。
#[must_use]
pub fn endpoint_of(addr: &Multiaddr) -> meshline_transport::Endpoint {
    meshline_transport::Endpoint::new(addr.to_vec())
}

/// 判断一条地址是否是中继 circuit 地址。
#[must_use]
pub fn is_circuit(addr: &Multiaddr) -> bool {
    is_relayed(addr)
}
