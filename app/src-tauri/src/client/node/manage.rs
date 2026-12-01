// SPDX-License-Identifier: GPL-3.0-or-later
//! 群组与 Channel 的管理：建群、增删成员、改群名、建频道、订阅。
//!
//! 这些动作的授权都在节点里：群管理记录由群主密钥签名，频道分发信封由所有者签发。外壳只把标识
//! 与名字递进去，回来的失败原样交给界面——这里不做「看起来成功了」的补办。
//!
//! 每个动作成功之后都重新读一次会话详情：成员名单以节点为准，界面不自己拼。

use meshline_core::IdentityId;

use super::{NodeClientApi, error, traffic};
use crate::client::errors::ClientApiError;
use crate::client::types::ConversationDetail;

impl NodeClientApi {
    /// 建一个群。返回建好的群的详情。
    pub(super) fn create_group(
        &self,
        name: &str,
        members: &[String],
    ) -> Result<ConversationDetail, ClientApiError> {
        let members = identities("createGroup", members)?;
        let id = self.host.run(async {
            let node = self.host.ensure_node().await?;
            node.create_group(name, members)
                .await
                .map_err(|error| error::node_failure("createGroup", &error))
        })?;
        self.detail_of(&traffic::conversation_id(
            meshline_node::conversation::ConversationRef::Group(id),
        ))
    }

    /// 改群名。
    pub(super) fn rename_group(
        &self,
        conversation_id: &str,
        name: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        let group = group_of("renameGroup", conversation_id)?;
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            node.rename_group(group, name)
                .await
                .map_err(|error| error::node_failure("renameGroup", &error))
        })?;
        self.detail_of(conversation_id)
    }

    /// 把一个身份加进群。
    pub(super) fn add_group_member(
        &self,
        conversation_id: &str,
        member: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        let group = group_of("addGroupMember", conversation_id)?;
        let member = traffic::identity(member)?;
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            node.add_group_member(group, member)
                .await
                .map_err(|error| error::node_failure("addGroupMember", &error))
        })?;
        self.detail_of(conversation_id)
    }

    /// 把一个身份移出群。
    pub(super) fn remove_group_member(
        &self,
        conversation_id: &str,
        member: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        let group = group_of("removeGroupMember", conversation_id)?;
        let member = traffic::identity(member)?;
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            node.remove_group_member(group, member)
                .await
                .map_err(|error| error::node_failure("removeGroupMember", &error))
        })?;
        self.detail_of(conversation_id)
    }

    /// 建一个 Channel，并把密钥分发给指定的订阅者。
    pub(super) fn create_channel(
        &self,
        name: &str,
        subscribers: &[String],
    ) -> Result<ConversationDetail, ClientApiError> {
        let subscribers = identities("createChannel", subscribers)?;
        let id = self.host.run(async {
            let node = self.host.ensure_node().await?;
            // 分发信封是封给订阅者设备的，所以先与它们交换密钥材料。
            self.ensure_sessions(&node, subscribers.clone()).await?;
            node.create_channel(name, subscribers)
                .await
                .map_err(|error| error::node_failure("createChannel", &error))
        })?;
        self.detail_of(&traffic::conversation_id(
            meshline_node::conversation::ConversationRef::Channel(id),
        ))
    }

    /// 请频道所有者把密钥分发给自己。请求发出不等于订阅成功，界面下一轮读列表才看得到。
    pub(super) fn subscribe_channel(
        &self,
        owner: &str,
        channel: &str,
    ) -> Result<(), ClientApiError> {
        let owner = traffic::identity(owner)?;
        let meshline_node::conversation::ConversationRef::Channel(channel) =
            traffic::conversation_ref(channel)?
        else {
            return Err(ClientApiError::invalid_request(
                "subscribeChannel",
                "第二个参数必须是 Channel 的会话标识".to_owned(),
            ));
        };
        self.host.run(async {
            let node = self.host.ensure_node().await?;
            // 所有者要封一份发给本端设备的分发信封，所以先交换密钥材料。
            self.ensure_sessions(&node, vec![owner]).await?;
            node.subscribe_channel(owner, channel)
                .await
                .map_err(|error| error::node_failure("subscribeChannel", &error))
        })
    }
}

fn group_of(
    operation: &str,
    conversation_id: &str,
) -> Result<meshline_crypto::GroupId, ClientApiError> {
    match traffic::conversation_ref(conversation_id)? {
        meshline_node::conversation::ConversationRef::Group(group) => Ok(group),
        _ => Err(ClientApiError::invalid_request(
            operation,
            format!("{conversation_id} 不是群组的会话标识"),
        )),
    }
}

fn identities(operation: &str, ids: &[String]) -> Result<Vec<IdentityId>, ClientApiError> {
    ids.iter()
        .map(|id| traffic::identity(id))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|failure| ClientApiError {
            operation: operation.to_owned(),
            ..failure
        })
}
