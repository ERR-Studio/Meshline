//! 联系人的交换与登记（`C-ID-1`：只在本地保存，交换在线下完成）。

use meshline_core::IdentityId;

use crate::contacts::ContactRecord;
use crate::error::NodeError;
use crate::hex;
use crate::node::{Node, PEER_BUDGET, now_ms};
use crate::transport;

impl Node {
    /// 本端的联系人文本（二维码/短码交换的另一半：邀请 + 端点 + 设备授权）。
    ///
    /// # Errors
    ///
    /// 本端还没有监听地址、或授权记录无法编码时返回错误。
    pub async fn contact_card(&self) -> Result<String, NodeError> {
        let address = self
            .channel
            .inner()
            .wait_listen_address(PEER_BUDGET)
            .await?;
        let record = ContactRecord {
            offer: self.offer.to_compact_string(),
            node: hex::encode(self.local_node.as_bytes()),
            addr: address.to_string(),
            auth: vec![hex::encode(&self.keystore.authorization()?.to_bytes()?)],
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
