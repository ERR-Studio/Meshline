// SPDX-License-Identifier: GPL-3.0-or-later
//! 把一个地址交给路由表或直接拨过去。
//!
//! 地址在这个 crate 里也是字符串：ADR-0012 的条目与记录存的就是多地址串。解析失败的串只是
//! 别人给了一条坏地址，不算错误。

use libp2p::Multiaddr;
use meshline_core::NodeId;

use super::handle::DhtHandle;
use super::switch::terminal_peer;
use super::types::DhtCommand;
use crate::identity::peer_id_of;

impl DhtHandle {
    /// 把一批地址登记进路由表，返回真正被接受的条数。
    ///
    /// 地址写成多地址串（ADR-0012 里 bootstrap 条目、peer 记录存的都是这个形状）。能解析、且带
    /// 了 `/p2p/<peer>` 的才登记；解析不了的直接丢弃，不算错误——那只是别人给了一条坏地址。
    pub fn add_addresses(&self, addresses: &[String]) -> usize {
        let parsed: Vec<Multiaddr> = addresses
            .iter()
            .filter_map(|address| address.parse().ok())
            .collect();
        let accepted = parsed.len();
        if !parsed.is_empty() {
            let _ = self.commands.send(DhtCommand::Add(parsed));
        }
        accepted
    }

    /// 直接拨一批**属于某个对端**的地址，返回真正发起拨号的条数。
    ///
    /// 只拨地址里最后一个 `/p2p/` 与 `node` 一致的那些：bootstrap 条目把「这个条目是谁」与「它的
    /// 地址」分开存，如果不在这里对上，一条条目就能用别人的身份把你引到它自己的节点上——
    /// 版本链比对的是条目身份，不比对地址里的身份。
    pub fn dial_for(&self, node: &[u8; 32], addresses: &[String]) -> usize {
        let expected = NodeId::from_bytes(*node);
        let Ok(expected_peer) = peer_id_of(expected) else {
            return 0;
        };
        let mut started = 0;
        for address in addresses {
            let Ok(parsed) = address.parse::<Multiaddr>() else {
                continue;
            };
            if terminal_peer(&parsed) != Some(expected_peer) {
                continue;
            }
            if self.shared.dial(parsed) {
                started += 1;
            }
        }
        started
    }

    /// 直接拨一批地址，返回真正发起拨号的条数。
    ///
    /// 这是「启动时先拨 bootstrap 列表」的那一步：先建立连接，路由表由 identify 之后的对端地址
    /// 填充。拨不通的地址只是一个失败的拨号，不会以「已知对端」的身份留在路由表里——死条目因此
    /// 不会污染后续发现。
    pub fn dial(&self, addresses: &[String]) -> usize {
        let mut started = 0;
        for address in addresses {
            if let Ok(parsed) = address.parse::<Multiaddr>()
                && self.shared.dial(parsed)
            {
                started += 1;
            }
        }
        started
    }
}
