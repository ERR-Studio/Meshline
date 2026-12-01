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

    /// 重启之后把每个群重新接回消息服务：成员门、自己的新链、以及成员手上的链。
    ///
    /// 三件事都要做，缺一件这个群就是「看得到、用不了」：
    ///
    /// - **成员门**：`publish_group_state` 是唯一写成员名单的入口，重启之后不跑它，收件端的成员检查
    ///   就查不到名单，被移出的人照样能发（门是失败的，不是关着的）。
    /// - **自己的链**：链不落盘（见 [`crate::node::group_store`]），重启生成一条更高纪元的新链，交给
    ///   成员是正常换钥路径，不是补丁。
    /// - **成员的链**：成员手上那条通往本端的链，本端重启之后也没有了。向每个成员要一次——他们还在
    ///   跑，链也还在；不然本端读不了他们的消息，而且这条消息连确认都回不了。
    pub(crate) async fn restore_groups(&self) {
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
            if let Err(error) = self.publish_group_state(id).await {
                self.log(
                    LogLevel::Warn,
                    &format!("could not reinstall a restored group: {error}"),
                );
            }
            for member in members.iter().filter(|member| **member != self.identity()) {
                // 一个成员够不着不该挡住其余成员：这里要的是「尽量都对上」，不是一次全成。
                let _ = self.share_chain(id, *member).await;
                if let Ok(contact) = self.contact_or_err(*member).await {
                    let ask = NodeFrame::GroupKeyRequest(id.as_bytes().to_vec());
                    // 要不到就等下一次：读不了消息时会再要一遍（见 [`Node::ask_group_keys`]），不该
                    // 在启动这一步卡住。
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
