//! 群组：建群、增删成员、改群名、在群里发消息。管理动作一律由群主密钥签名。
//!
//! 授权不是「调用方说自己是谁」，而是「记录上带着群主密钥的签名」：这三种动作都是
//! [`meshline_message::Group`] 签出的 [`GroupRecord`]，签名用的是本端密钥与群主身份比对。不是群主
//! 的一方签不出能通过校验的记录，本地调用会在这里就失败——不等到对端拒收。
//!
//! 每签一条记录，群主就把它连同之前的整串记录广播给成员：记录很小，而「补齐状态」和「跟着走」
//! 用的是同一条路径，成员落后多少条都能追上。

mod message;
mod state;
mod wire;

use meshline_core::IdentityId;
use meshline_crypto::GroupId;
use meshline_message::{Group, GroupRecord};

use crate::error::NodeError;
use crate::hex;
use crate::node::groups::HeldGroup;
use crate::node::{Node, now_ms};

impl Node {
    /// 建一个群，并把成员逐个加进来。
    ///
    /// 群先建成「只有群主」，再加成员签名——这样成员拿到的记录流就是完整的真相，重放即可重现
    /// 群状态（见 [`meshline_message::Group::replay`]）。
    ///
    /// # Errors
    ///
    /// 某个成员不是联系人、或广播记录时通道发不出去时返回错误。群在本端已经建好，重试不会建出
    /// 第二个群（群标识由群主公钥与群名派生）。
    pub async fn create_group(
        &self,
        name: &str,
        members: Vec<IdentityId>,
    ) -> Result<GroupId, NodeError> {
        let owner = *self.keystore.identity().public();
        let group = Group::create(&owner, name, []);
        let id = group.id();
        let key = meshline_crypto::SenderKey::generate(id, 0)?;
        let mut groups = self.groups.lock().await;
        // 同名同群的标识是派生的，所以「再建一次」不是新建，而是同一个群：覆盖它会换掉版本号与
        // 发送链，成员那边会拒绝后面的记录。已经在本端就拒绝，而不是悄悄把它重置成版本 1。
        if groups.contains_key(&id) {
            return Err(NodeError::DuplicateGroup {
                group: hex::encode(id.as_bytes()),
            });
        }
        groups.insert(
            id,
            HeldGroup {
                group,
                owner,
                anchor: name.to_owned(),
                records: Vec::new(),
                key: Some(key),
            },
        );
        drop(groups);
        self.publish_group_state(id).await?;
        for member in members {
            self.add_group_member(id, member).await?;
        }
        Ok(id)
    }

    /// 把一个人加进群。只有群主签得出这条记录。
    ///
    /// # Errors
    ///
    /// 本端不是群主、群不在本端、或广播时通道发不出去时返回错误。
    pub async fn add_group_member(&self, id: GroupId, member: IdentityId) -> Result<(), NodeError> {
        self.sign_and_apply(id, |group| {
            group.add_member(self.keystore.identity(), member, now_ms())
        })
        .await?;
        self.share_chain(id, member).await
    }

    /// 把一个人从群里移除。
    ///
    /// # Errors
    ///
    /// 本端不是群主、群不在本端、或广播时通道发不出去时返回错误。
    pub async fn remove_group_member(
        &self,
        id: GroupId,
        member: IdentityId,
    ) -> Result<(), NodeError> {
        self.sign_and_apply(id, |group| {
            group.remove_member(self.keystore.identity(), member, now_ms())
        })
        .await
        .map(|_revision| ())
    }

    /// 改群名。
    ///
    /// # Errors
    ///
    /// 本端不是群主、群不在本端、或广播时通道发不出去时返回错误。
    pub async fn rename_group(&self, id: GroupId, name: &str) -> Result<(), NodeError> {
        self.sign_and_apply(id, |group| {
            group.rename(self.keystore.identity(), name, now_ms())
        })
        .await
        .map(|_revision| ())
    }

    /// 本端持有的一个群。
    pub async fn group(&self, id: GroupId) -> Option<crate::node::groups::GroupView> {
        self.groups.lock().await.get(&id).map(HeldGroup::view)
    }

    /// 本端持有的全部群，按群标识排序。
    pub async fn groups(&self) -> Vec<crate::node::groups::GroupView> {
        self.groups
            .lock()
            .await
            .values()
            .map(HeldGroup::view)
            .collect()
    }

    /// 签一条管理记录、应用到本端、然后广播给成员。
    async fn sign_and_apply(
        &self,
        id: GroupId,
        sign: impl FnOnce(&Group) -> Result<GroupRecord, meshline_message::MessageError>,
    ) -> Result<u64, NodeError> {
        let (revision, removed) = {
            let mut groups = self.groups.lock().await;
            let held = groups.get_mut(&id).ok_or_else(|| NodeError::UnknownGroup {
                group: hex::encode(id.as_bytes()),
            })?;
            let record = sign(&held.group)?;
            let removed = match record.op() {
                meshline_message::ManagementOp::Remove(member) => Some(*member),
                meshline_message::ManagementOp::Add(_)
                | meshline_message::ManagementOp::Rename(_) => None,
            };
            held.group.apply(&record, &held.owner)?;
            held.records.push(record);
            (held.group.revision(), removed)
        };
        // 被移出的人也要收到这条记录：他得知道自己已经不在群里，否则会继续往群里发。
        self.broadcast_log(id, removed).await?;
        self.publish_group_state(id).await?;
        Ok(revision)
    }

    /// 把整串记录发给每个成员（除本端），外加一条移出记录指向的那个人。
    async fn broadcast_log(&self, id: GroupId, extra: Option<IdentityId>) -> Result<(), NodeError> {
        let (frame, members) = {
            let groups = self.groups.lock().await;
            let held = groups.get(&id).ok_or_else(|| NodeError::UnknownGroup {
                group: hex::encode(id.as_bytes()),
            })?;
            let frame = wire::encode_log(held)?;
            let mut members: Vec<IdentityId> = held
                .group
                .conversation()
                .members()
                .copied()
                .filter(|member| *member != self.identity())
                .collect();
            if let Some(member) = extra {
                if member != self.identity() && !members.contains(&member) {
                    members.push(member);
                }
            }
            (frame, members)
        };
        for member in members {
            // 成员不一定是联系人（例如自己被别人加进群，群主是联系人、其他成员不是）：
            // 没有联系人记录就没有端点，跳过而不是让整次广播失败。
            if let Ok(contact) = self.contact_or_err(member).await {
                self.send_frame(contact.node, frame.clone()).await?;
            }
        }
        Ok(())
    }
}
