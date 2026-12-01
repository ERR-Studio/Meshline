// SPDX-License-Identifier: GPL-3.0-or-later
//! 一跳代理查询：本端把键交给一个已连接的对端，由它去问 DHT（ADR-0012 第 4 节）。
//!
//! 这是默认查询路径，不是可选优化：最终解析记录的节点看到的是代理者的地址。

use std::time::Duration;

use meshline_core::NodeId;

use super::handle::DhtHandle;
use super::proxy;
use super::types::{DhtError, DhtRecord};
use crate::identity::peer_id_of;

impl DhtHandle {
    /// 经一个已连接的对端转发一次查询（ADR-0012 第 4 节的默认路径）。
    ///
    /// 本端不进入这次查询的路径：代理对端自己去问 DHT，最终解析节点看到的是对端的地址。
    ///
    /// # Errors
    ///
    /// 对端不可达、协议未打通、预算用完，或代理返回的数据超过 `max_value_bytes` 时返回错误。
    pub async fn get_via(
        &self,
        proxy_peer: NodeId,
        key: [u8; 32],
        max_value_bytes: usize,
        budget: Duration,
    ) -> Result<Option<DhtRecord>, DhtError> {
        let peer = peer_id_of(proxy_peer).map_err(|_| DhtError::Proxy {
            reason: "proxy peer id is not an ed25519 identity",
        })?;
        let mut control = self.control.clone();
        let value = proxy::ask(&mut control, peer, &key, max_value_bytes, budget).await?;
        Ok(value.map(|value| DhtRecord {
            key,
            value,
            publisher: None,
        }))
    }
}
