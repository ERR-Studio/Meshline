//! 群记录与链分发的线格式，以及收下它们时做的事。
//!
//! 收到的记录一律先用群主公钥验签、再按版本号接上：签名不对、版本跳号、或者根本不属于这个群，
//! 都拒绝，本端状态不变。别人的节点说什么不算数，只有群主的签名算数。

use meshline_core::{IdentityId, NodeId};
use meshline_crypto::{GroupId, SenderKeyDistribution};
use meshline_message::{Group, GroupRecord};

use crate::error::NodeError;
use crate::node::Node;
use crate::node::groups::HeldGroup;
use crate::wire::bytes::Reader;
use crate::wire::bytes::put_bytes;

/// 把「群主身份 + 群名 + 全部记录」编成一帧。
///
/// # Errors
///
/// 字段大到写不进去时返回错误。
pub(crate) fn encode_log(held: &HeldGroup) -> Result<crate::wire::NodeFrame, NodeError> {
    let mut out = Vec::with_capacity(128 + held.records.len() * 160);
    out.extend_from_slice(held.owner.id().as_bytes());
    put_bytes(&mut out, held.anchor.as_bytes())?;
    out.extend_from_slice(&(held.records.len() as u32).to_be_bytes());
    for record in &held.records {
        put_bytes(&mut out, &record.to_bytes())?;
    }
    Ok(crate::wire::NodeFrame::GroupLog(out))
}

impl Node {
    /// 收下一条群记录流：新群就重放出来，已有的群就按版本接上后面的记录。
    pub(crate) async fn install_group_log(
        &self,
        _from: NodeId,
        bytes: &[u8],
    ) -> Result<(), NodeError> {
        let mut reader = Reader::new(bytes);
        let owner_id = IdentityId::from_bytes(reader.id()?);
        let anchor = std::str::from_utf8(reader.bytes()?)
            .map_err(|_| NodeError::Malformed {
                what: "a group name is not UTF-8",
            })?
            .to_owned();
        let count = reader.u32()?;
        let mut records = Vec::with_capacity(count as usize);
        for _ in 0..count {
            records.push(GroupRecord::from_bytes(reader.bytes()?)?);
        }
        if reader.remaining() != 0 {
            return Err(NodeError::Malformed {
                what: "a group log carries trailing bytes",
            });
        }
        let owner = self.identity_public_of(owner_id).await?;
        let id = GroupId::derive(&owner, &anchor);
        let installed = {
            let mut groups = self.groups.lock().await;
            match groups.get_mut(&id) {
                Some(held) => {
                    for record in records {
                        if record.revision() <= held.group.revision() {
                            // 重复转发或旧记录：按版本号跳过，不报错。
                            continue;
                        }
                        held.group.apply(&record, &owner)?;
                        held.records.push(record);
                    }
                    None
                }
                None => {
                    let group = Group::replay(&owner, &anchor, &records)?;
                    let key = meshline_crypto::SenderKey::generate(group.id(), 0)?;
                    groups.insert(
                        id,
                        HeldGroup {
                            group,
                            owner,
                            anchor,
                            records,
                            key: Some(key),
                        },
                    );
                    Some(id)
                }
            }
        };
        // 新装上的群：把自己的发送链起点交给其他成员，否则他们说不出「谁在说」。
        if let Some(id) = installed {
            let members: Vec<IdentityId> = self
                .group(id)
                .await
                .map(|view| view.members.into_iter().collect())
                .unwrap_or_default();
            for member in members {
                if member != self.identity() {
                    self.share_chain(id, member).await?;
                }
            }
        }
        Ok(())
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
