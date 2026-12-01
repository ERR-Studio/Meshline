// SPDX-License-Identifier: GPL-3.0-or-later
//! 群状态的两种「让盘上与新状态一致」的动作：写完盘之后刷新成员门，以及重启之后的恢复。
//!
//! 拆出来只为一件事：群管理本身是一条条动作，这两个是它们共同的尾巴。

use meshline_core::IdentityId;
use meshline_crypto::GroupId;

use crate::config::LogLevel;
use crate::error::NodeError;
use crate::hex;
use crate::node::Node;
use crate::wire::NodeFrame;

impl Node {
    /// 把群状态写进盘、并刷新消息服务的成员门。
    ///
    /// 一次改动要落两处：文件（重启之后还在）与内存里的成员名单（收件端据此拒绝已不在群里的人）。
    /// 两步都做，或者都不做——所以它们在同一个入口里。
    pub(crate) async fn publish_group_state(&self, id: GroupId) -> Result<(), NodeError> {
        let members = {
            let groups = self.groups.lock().await;
            let Some(held) = groups.get(&id) else {
                return Ok(());
            };
            crate::node::group_store::save(&self.vault, &self.groups_dir, held)?;
            held.group
                .conversation()
                .members()
                .copied()
                .collect::<Vec<_>>()
        };
        self.message.lock().await.install_group_members(id, members);
        Ok(())
    }

    /// 重启之后把每个群重新接回消息服务。
    ///
    /// 两件事分开做，理由不同：
    ///
    /// - **成员门**必须同步做完：节点开始收消息之前门就得在。`publish_group_state` 是唯一写成员
    ///   名单的入口，重启之后不跑它，收件端的成员检查就查不到名单，被移出的人照样能发——门是失败
    ///   的，不是关着的。
    /// - **发送链**要拨号，慢且可能失败，所以交给后台任务：启动不该卡在几个够不着的成员上。链可以
    ///   晚到（读不了消息时还会再要一次，见 [`Node::ask_group_keys`]），门不行。
    ///
    /// 落盘失败的那个群不参与换钥：纪元没写进盘，下一次重启还会再发同一个纪元，成员会当成旧的丢掉。
    pub(crate) async fn restore_groups(self: &std::sync::Arc<Self>) {
        let mut ready: Vec<(GroupId, Vec<IdentityId>)> = Vec::new();
        for (id, members) in self.restored_group_members().await {
            match self.publish_group_state(id).await {
                Ok(()) => ready.push((id, members)),
                Err(error) => self.log(
                    LogLevel::Warn,
                    &format!("could not reinstall a restored group: {error}"),
                ),
            }
        }
        let node = std::sync::Arc::clone(self);
        tokio::spawn(async move { node.share_restored_chains(ready).await });
    }

    /// 本端持有的群与它们的成员。
    async fn restored_group_members(&self) -> Vec<(GroupId, Vec<IdentityId>)> {
        self.groups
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
                        .collect::<Vec<_>>(),
                )
            })
            .collect()
    }

    /// 把新的发送链交给每个成员，并问他们各要一次自己的。
    async fn share_restored_chains(&self, groups: Vec<(GroupId, Vec<IdentityId>)>) {
        for (id, members) in groups {
            for member in members.iter().filter(|member| **member != self.identity()) {
                // 一个成员够不着不该挡住其余成员：这里要的是「尽量都对上」，不是一次全成。
                let _ = self.share_chain(id, *member).await;
                if let Ok(contact) = self.contact_or_err(*member).await {
                    let ask = NodeFrame::GroupKeyRequest(id.as_bytes().to_vec());
                    let _ = self.send_frame(contact.node, ask).await;
                }
            }
        }
    }
}

impl Node {
    /// 把整串记录发给每个成员（除本端），外加一条移出记录指向的那个人。
    pub(super) async fn broadcast_log(
        &self,
        id: GroupId,
        extra: Option<IdentityId>,
    ) -> Result<(), NodeError> {
        let (frame, members) = {
            let groups = self.groups.lock().await;
            let held = groups.get(&id).ok_or_else(|| NodeError::UnknownGroup {
                group: hex::encode(id.as_bytes()),
            })?;
            let frame = super::wire::encode_log(held)?;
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
        let mut first_error = None;
        for member in members {
            // 成员不一定是联系人（例如自己被别人加进群，群主是联系人、其他成员不是）：
            // 没有联系人记录就没有端点，跳过而不是让整次广播失败。
            if let Ok(contact) = self.contact_or_err(member).await {
                // 一个人够不着不该让后面的人都收不到：先发完，再把第一个错误报上去。
                if let Err(error) = self.send_frame(contact.node, frame.clone()).await {
                    first_error.get_or_insert(error);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}
