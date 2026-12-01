//! 读路径：启动快照、会话列表、一个会话的消息。
//!
//! 三条都是「节点说是什么就是什么」：角色来自节点解析过的配置，会话来自节点自己的联系人簿，
//! 三态状态每次都重新问节点，不用本端记的旧值冒充。

use meshline_node::Capability;

use super::{NodeClientApi, view};
use crate::client::errors::ClientApiError;
use crate::client::startup::{NodeStatus, Provenance, Startup};
use crate::client::types::{ConversationView, MessageView};

use super::balance::IncentiveClientStandIn;

impl NodeClientApi {
    /// 启动快照：角色来自节点解析过的配置，节点状态就是刚才那次启动的结果。
    pub(super) fn snapshot(&self) -> Result<Startup, ClientApiError> {
        let profile = self.host.profile()?;
        let node = self.host.attempt();
        Ok(Startup {
            role: profile.snapshot.clone(),
            capabilities: Capability::COMPILED_IN
                .iter()
                .map(|capability| super::capability_key(*capability).to_owned())
                .collect(),
            node_version: env!("CARGO_PKG_VERSION").to_owned(),
            provenance: if node.is_some() {
                Provenance::Node
            } else {
                Provenance::Unavailable
            },
            node: NodeStatus {
                running: node.is_some(),
                failure: self.host.failure().map(|failure| failure.detail),
                identity: node
                    .as_ref()
                    .map(|node| meshline_crypto::Fingerprint::of(&node.identity()).to_text()),
                node_id: node.as_ref().map(|node| node.node_id().to_string()),
            },
            stand_ins: vec![IncentiveClientStandIn::NAME.to_owned()],
        })
    }

    /// 会话列表：节点联系人簿里的每一个私聊对端。
    pub(super) fn conversation_views(&self) -> Result<Vec<ConversationView>, ClientApiError> {
        let node = self.host.node_for("conversations")?;
        let me = node.identity();
        let contacts = self.host.contacts("conversations")?;
        let transcript =
            self.host.transcript().lock().map_err(|_| {
                ClientApiError::internal("conversations", "会话记录已损坏".to_owned())
            })?;
        Ok(contacts
            .iter()
            .filter(|contact| contact.identity() != me)
            .map(|contact| {
                let id = view::conversation_id(contact.identity());
                view::conversation(contact, transcript.last_at(&id))
            })
            .collect())
    }

    /// 一个会话的消息：本端记录 + 每次向节点重新问到的三态状态。
    pub(super) fn transcript_of(
        &self,
        conversation_id: &str,
    ) -> Result<Vec<MessageView>, ClientApiError> {
        let peer = view::peer(conversation_id)?;
        let node = self.host.node_for("messages")?;
        if !self
            .host
            .contacts("messages")?
            .iter()
            .any(|contact| contact.identity() == peer)
        {
            return Err(ClientApiError::not_found("messages", "这个会话"));
        }
        let states = self.host.run(async {
            // 先在本端记录里取出「需要问节点」的消息编号，锁在这里就放开：下面每一次问都会 await。
            let ids: Vec<_> = {
                let mut transcript = self.host.transcript().lock().map_err(|_| {
                    ClientApiError::internal("messages", "会话记录已损坏".to_owned())
                })?;
                transcript
                    .entries_mut(conversation_id)
                    .iter()
                    .filter_map(|entry| entry.node_id)
                    .collect()
            };
            let mut states = Vec::with_capacity(ids.len());
            for id in ids {
                if let Ok(state) = node.message_state(&id).await {
                    states.push((id, view::state(state)));
                }
            }
            Ok(states)
        })?;
        let transcript = self
            .host
            .transcript()
            .lock()
            .map_err(|_| ClientApiError::internal("messages", "会话记录已损坏".to_owned()))?;
        let mut messages = transcript.messages(conversation_id);
        for message in &mut messages {
            for (id, state) in &states {
                if id.to_string() == message.id {
                    message.state = *state;
                }
            }
        }
        Ok(messages)
    }
}
