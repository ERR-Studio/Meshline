//! 群状态的两种「让盘上与新状态一致」的动作：写完盘之后刷新成员门，以及重启之后重新分发发送链。
//!
//! 拆出来只为一件事：群管理本身是一条条动作，这两个是它们共同的尾巴。

use meshline_core::IdentityId;
use meshline_crypto::GroupId;

use crate::error::NodeError;
use crate::node::Node;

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
            crate::node::group_store::save(&self.groups_dir, held)?;
            held.group
                .conversation()
                .members()
                .copied()
                .collect::<Vec<_>>()
        };
        self.message.lock().await.install_group_members(id, members);
        Ok(())
    }

    /// 重启之后把新的发送链交给每个成员。
    ///
    /// 发送链不落盘（见 [`crate::node::group_store`]）：重启会生成一条更高纪元的链，成员只接受前进的
    /// 分发记录，所以这一步是「换钥」的正常路径，不是补丁。
    pub(crate) async fn reshare_group_chains(&self) {
        let groups: Vec<(GroupId, Vec<IdentityId>)> = self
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
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        for (id, members) in groups {
            for member in members {
                if member != self.identity() {
                    let _ = self.share_chain(id, member).await;
                }
            }
        }
    }
}
