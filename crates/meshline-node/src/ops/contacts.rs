// SPDX-License-Identifier: GPL-3.0-or-later
//! 联系人的交换与登记（`C-ID-1`：只在本地保存，交换在线下完成）。

use meshline_core::IdentityId;

use crate::contacts::ContactRecord;
use crate::error::NodeError;
use crate::hex;
use crate::node::{Node, PEER_BUDGET, now_ms};
use crate::transport;

/// 这条监听地址是否可以写给别人去拨。
fn is_dialable(address: &libp2p::Multiaddr) -> bool {
    use libp2p::multiaddr::Protocol;
    let mut port = None;
    for protocol in address.iter() {
        match protocol {
            Protocol::Ip4(ip) if ip.is_unspecified() => return false,
            Protocol::Ip6(ip) if ip.is_unspecified() => return false,
            Protocol::Tcp(value) | Protocol::Udp(value) => port = Some(value),
            _ => {}
        }
    }
    // 传输可以是 TCP 也可以是 QUIC：判据只有「端口已解析、不是通配地址」，不是哪一种传输。
    matches!(port, Some(value) if value != 0)
}

impl Node {
    /// 一个**可以对拨**的本端地址。
    ///
    /// `wait_listen_address` 给出的是第一个监听事件，在负载下它有时还是配置里的
    /// `/tcp/0`——端口尚未解析，写进联系人文本就等于给对端一个拨不通的地址。这里只接受带真实端口、
    /// 且不是通配地址的条目，等不到就报超时。
    async fn dialable_address(&self) -> Result<libp2p::Multiaddr, NodeError> {
        let deadline = std::time::Instant::now() + PEER_BUDGET;
        loop {
            if let Some(address) = self
                .channel
                .inner()
                .channel_ref()
                .listen_addresses()
                .into_iter()
                .find(is_dialable)
            {
                return Ok(address);
            }
            if std::time::Instant::now() >= deadline {
                return Err(NodeError::Timeout {
                    what: "a dialable listen address",
                    after: PEER_BUDGET,
                });
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    /// 本端的联系人文本（二维码/短码交换的另一半：邀请 + 端点 + 设备授权）。
    ///
    /// # Errors
    ///
    /// 本端还没有监听地址、或授权记录无法编码时返回错误。
    pub async fn contact_card(&self) -> Result<String, NodeError> {
        let address = self.dialable_address().await?;
        let record = ContactRecord {
            offer: self.offer.to_compact_string(),
            node: hex::encode(self.local_node.as_bytes()),
            addr: address.to_string(),
            auth: vec![hex::encode(&self.keystore.authorization()?.to_bytes()?)],
            storage: self.config.storage.enabled,
        };
        toml::to_string(&record).map_err(|error| NodeError::Contact {
            reason: error.to_string(),
        })
    }

    /// 收下对端的联系人文本，持久化，并把它的端点登记给通道。
    ///
    /// # Errors
    ///
    /// 文本不合法、授权记录验签失败、端点无效或写文件失败时返回错误。
    pub async fn add_contact(&self, text: &str) -> Result<IdentityId, NodeError> {
        let mut contacts = self.contacts.lock().await;
        let identity = contacts.accept(text, now_ms())?;
        let contact = contacts
            .get(&identity)
            .cloned()
            .ok_or(NodeError::UnknownContact {
                identity: identity.to_string(),
            })?;
        drop(contacts);
        self.log(
            crate::config::LogLevel::Debug,
            &format!(
                "contact {} dials {node} at {addr}",
                contact.name(),
                node = hex::encode(contact.node.as_bytes()),
                addr = contact.addr
            ),
        );
        transport::register_peer(self.channel.as_ref(), &contact).await?;
        Ok(identity)
    }

    pub(crate) async fn contact_or_err(
        &self,
        peer: IdentityId,
    ) -> Result<crate::contacts::Contact, NodeError> {
        self.contacts
            .lock()
            .await
            .get(&peer)
            .cloned()
            .ok_or(NodeError::UnknownContact {
                identity: peer.to_string(),
            })
    }
}
