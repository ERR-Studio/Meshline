//! 群记录与链分发的线格式，以及收下它们时做的事。
//!
//! 收到的记录一律先用群主公钥验签、再按版本号接上：签名不对、版本跳号、或者根本不属于这个群，
//! 都拒绝，本端状态不变。别人的节点说什么不算数，只有群主的签名算数。

use meshline_core::{IdentityId, NodeId};
use meshline_crypto::{GroupId, SenderKeyDistribution};
use meshline_message::{Group, GroupRecord};

use std::collections::BTreeSet;

use crate::error::NodeError;
use crate::node::Node;
use crate::node::groups::HeldGroup;
use crate::wire::bytes::Reader;
use crate::wire::bytes::put_bytes;

/// 一条群记录流最多接受多少条记录。群管理是低频动作，超过它说明帧坏了或有人在构造。
const MAX_RECORDS: usize = 4_096;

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
        let count = reader.u32()? as usize;
        // 计数来自不可信字节：先按「每条记录至少一个四字节长度前缀」核一遍剩余字节，再分配。
        // 不核的话一个 `count = u32::MAX` 的空帧就能让本端去要 4 G 条记录的容量。
        if count > MAX_RECORDS || count.saturating_mul(4) > reader.remaining() {
            return Err(NodeError::Malformed {
                what: "a group log declares more records than it carries",
            });
        }
        let mut records = Vec::with_capacity(count);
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
        let (fresh, joined) = {
            let mut groups = self.groups.lock().await;
            match groups.get_mut(&id) {
                Some(held) => {
                    let before: BTreeSet<IdentityId> =
                        held.group.conversation().members().copied().collect();
                    for record in records {
                        if record.revision() <= held.group.revision() {
                            // 重复转发或旧记录：按版本号跳过，不报错。
                            continue;
                        }
                        held.group.apply(&record, &owner)?;
                        held.records.push(record);
                    }
                    let after: BTreeSet<IdentityId> =
                        held.group.conversation().members().copied().collect();
                    let joined: Vec<IdentityId> = after.difference(&before).copied().collect();
                    (None, joined)
                }
                None => {
                    let group = Group::replay(&owner, &anchor, &records)?;
                    let key = meshline_crypto::SenderKey::generate(group.id(), 0)?;
                    let members: Vec<IdentityId> =
                        group.conversation().members().copied().collect();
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
                    (Some(id), members)
                }
            }
        };
        // 被移出的人留着这个群：他发不出去（权限矩阵不给发布凭证），但群名与它名下的历史仍然
        // 走得到——把群整个删掉，历史就在盘上却没有任何路径能打开它。
        self.publish_group_state(id).await?;
        // 新成员要拿到每个既有发送者的当前链，否则他们解不开老成员发来的消息。新装上的群对每个
        // 成员都要发一遍；已有的群只发给刚加进来的人。
        let targets = fresh.map_or(joined, |_| vec![]);
        let targets = if fresh.is_some() {
            self.groups
                .lock()
                .await
                .get(&id)
                .map(|held| {
                    held.group
                        .conversation()
                        .members()
                        .copied()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        } else {
            targets
        };
        for member in targets {
            if member != self.identity() {
                self.share_chain(id, member).await?;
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
