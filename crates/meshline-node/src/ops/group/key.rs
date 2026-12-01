// SPDX-License-Identifier: GPL-3.0-or-later
//! 群发送链的两种来往：收下成员发来的一条链起点，以及被要的时候把自己的那条再发一次。
//!
//! 链不落盘（见 [`crate::node::group_store`]），所以「要一次」是重启之后的正常路径，不是补丁：
//! 重启丢掉的只是进程内的链，成员手上那条还在。

use meshline_core::NodeId;
use meshline_crypto::{GroupId, SenderKeyDistribution};

use crate::error::NodeError;
use crate::node::Node;

/// 两次「向成员要链」之间至少隔多久。重复要链是安全的（同一个纪元会被当成旧的丢掉），但一条读
/// 不了的消息会反复触发，没必要每次都说一遍。
const ASK_INTERVAL_MS: u64 = 2_000;

impl Node {
    /// 向每个群里的每个成员要一次它们的发送链。
    ///
    /// 这是「本端读不了某个成员的消息」时的补救：链不落盘，重启之后本端手上没有别人的链，而成员的
    /// 端点也可能刚换过（启动时那一轮要链可能因此没送到）。同一个纪元重复到达会被当成旧的丢掉，
    /// 所以多要几次没有副作用。
    pub(crate) async fn ask_group_keys(&self) {
        let now = crate::node::now_ms();
        {
            let Ok(mut last) = self.key_asks.lock() else {
                return;
            };
            if now.saturating_sub(*last) < ASK_INTERVAL_MS {
                return;
            }
            *last = now;
        }
        let groups: Vec<(GroupId, Vec<meshline_core::IdentityId>)> = self
            .groups
            .lock()
            .await
            .iter()
            .map(|(id, held)| {
                (
                    *id,
                    held.group
                        .conversation()
                        .members()
                        .copied()
                        .filter(|member| *member != self.identity())
                        .collect(),
                )
            })
            .collect();
        for (id, members) in groups {
            for member in members {
                if let Ok(contact) = self.contact_or_err(member).await {
                    let ask = crate::wire::NodeFrame::GroupKeyRequest(id.as_bytes().to_vec());
                    let _ = self.send_frame(contact.node, ask).await;
                }
            }
        }
    }

    /// 收下「把你在这个群里的当前链再发我一次」。
    ///
    /// 重启之后的兜底：本端重新装上一个群时，成员手上的链本端已经没有了（链不落盘），所以向成员要
    /// 一次。只有这个群的成员能要到东西——不是成员的话，连这条记录都不该发给他。
    pub(crate) async fn install_group_key_request(
        &self,
        from: NodeId,
        bytes: &[u8],
    ) -> Result<(), NodeError> {
        let channel: [u8; 32] = bytes.try_into().map_err(|_| NodeError::Malformed {
            what: "a group chain request is not a 32-byte group id",
        })?;
        let id = GroupId::from_bytes(channel);
        let requester = self
            .contacts
            .lock()
            .await
            .identity_of_node(&from)
            .ok_or_else(|| NodeError::UnknownContact {
                identity: from.to_string(),
            })?;
        let is_member = self
            .groups
            .lock()
            .await
            .get(&id)
            .is_some_and(|held| held.group.conversation().members().any(|m| *m == requester));
        if !is_member {
            return Err(NodeError::Message(
                meshline_message::MessageError::NotPermitted {
                    actor: requester,
                    kind: meshline_message::ConversationKind::Group,
                    action: meshline_message::Permission::Receive,
                },
            ));
        }
        self.share_chain(id, requester).await
    }

    /// 收下一份群发送链起点。
    ///
    /// 分发记录由发送设备签名，所以先按发送方联系人登记过的设备逐个验签，再装进消息服务。
    /// 重复送达是常态（传输层会重发），过旧的那一份按「已经收过」处理，不算失败。
    pub(crate) async fn install_group_key(
        &self,
        from: NodeId,
        bytes: &[u8],
    ) -> Result<(), NodeError> {
        let distribution = SenderKeyDistribution::from_bytes(bytes)?;
        let group = distribution.group();
        let sender = self
            .contacts
            .lock()
            .await
            .identity_of_node(&from)
            .ok_or_else(|| NodeError::UnknownContact {
                identity: from.to_string(),
            })?;
        let devices: Vec<meshline_crypto::DeviceDescriptor> = self
            .contacts
            .lock()
            .await
            .get(&sender)
            .map(|contact| contact.registry.authorized_descriptors().cloned().collect())
            .unwrap_or_default();
        let mut service = self.message.lock().await;
        for device in devices {
            match service.install_group_chain(&device, &distribution, group) {
                Ok(()) => return Ok(()),
                Err(meshline_message::MessageError::Crypto(
                    meshline_crypto::CryptoError::StaleDistribution { .. },
                )) => return Ok(()),
                Err(_) => continue,
            }
        }
        Err(NodeError::Malformed {
            what: "a group chain is not signed by any device this contact has registered",
        })
    }
}
