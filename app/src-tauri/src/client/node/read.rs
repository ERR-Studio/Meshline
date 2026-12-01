// SPDX-License-Identifier: GPL-3.0-or-later
//! 读路径：启动快照、会话列表、会话详情、一个会话的历史。
//!
//! 四条都是「节点说是什么就是什么」：角色来自节点解析过的配置，会话与成员来自节点自己的表，消息
//! 来自节点落盘的历史。外壳不留第二份记录——进程重启之后历史仍在，界面读到的就是重启前那些。

use meshline_node::Capability;

use super::view::{self, Labels};
use super::{NodeClientApi, traffic};
use crate::client::errors::{ClientApiError, ClientApiErrorKind};
use crate::client::startup::{NodeStatus, Provenance, Startup};
use crate::client::types::{ConversationDetail, ConversationView, MessagePage, MessageView};

use super::balance::IncentiveClientStandIn;

/// 一次读历史取多少条。与节点的默认页大小一致。
pub(super) const PAGE: usize = 50;

impl NodeClientApi {
    /// 启动快照：角色来自节点解析过的配置，节点状态就是刚才那次启动的结果。
    pub(super) fn snapshot(&self) -> Result<Startup, ClientApiError> {
        let profile = self.host.profile()?;
        let node = self.host.attempt();
        let failure = self.host.failure();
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
                failure: failure.as_ref().map(|failure| failure.detail.clone()),
                failure_kind: failure.as_ref().map(|failure| failure.kind),
                // 只有「锁着」这一条会变成「设口令」：别的失败里解锁根本不是下一步。
                vault_setup: failure
                    .as_ref()
                    .is_some_and(|failure| failure.kind == ClientApiErrorKind::VaultLocked)
                    && self.host.vault_setup_required(),
                identity: node
                    .as_ref()
                    .map(|node| meshline_crypto::Fingerprint::of(&node.identity()).to_text()),
                node_id: node.as_ref().map(|node| node.node_id().to_string()),
            },
            stand_ins: vec![IncentiveClientStandIn::NAME.to_owned()],
        })
    }

    /// 会话列表：私聊、群组与 Channel 一起出来，顺序由最近一条消息决定。
    pub(super) fn conversation_views(&self) -> Result<Vec<ConversationView>, ClientApiError> {
        let node = self.host.node_for("conversations")?;
        let me = node.identity();
        let labels = Labels::of(&self.host.contacts("conversations")?);
        self.host.run(async move {
            let mut conversations = node.conversations().await;
            conversations.sort_by_key(|summary| std::cmp::Reverse(summary.last_message_at_ms));
            Ok(conversations
                .iter()
                .map(|summary| view::summary(summary, &labels, me))
                .collect())
        })
    }

    /// 一个会话的细节：成员、所有者与标题。
    pub(super) fn detail_of(
        &self,
        conversation_id: &str,
    ) -> Result<ConversationDetail, ClientApiError> {
        let conversation = traffic::conversation_ref(conversation_id)?;
        let node = self.host.node_for("conversation")?;
        let me = node.identity();
        let labels = Labels::of(&self.host.contacts("conversation")?);
        self.host.run(async move {
            let summary = node
                .conversations()
                .await
                .into_iter()
                .find(|summary| summary.id == conversation)
                .ok_or_else(|| ClientApiError::not_found("conversation", "这个会话"))?;
            Ok(view::detail(&summary, &labels, me))
        })
    }

    /// 一个会话的一页历史。
    pub(super) fn page_of(
        &self,
        conversation_id: &str,
        after: Option<u64>,
    ) -> Result<MessagePage, ClientApiError> {
        let conversation = traffic::conversation_ref(conversation_id)?;
        let node = self.host.node_for("messages")?;
        let labels = Labels::of(&self.host.contacts("messages")?);
        // 回给界面的会话标识一律是节点的规范形式（`direct:`/`group:`/`channel:` 前缀），而不是
        // 调用方这次传进来的写法：同一段历史不该有两种标识。
        let canonical = traffic::conversation_id(conversation);
        self.host.run(async move {
            let page = node
                .history_page(conversation, after, PAGE)
                .await
                .map_err(|error| super::error::node_failure("messages", &error))?;
            Ok(MessagePage {
                messages: page
                    .entries
                    .iter()
                    .map(|entry| view::entry(entry, &canonical, &labels))
                    .collect(),
                next: page.next,
            })
        })
    }

    /// 一个会话的第一页历史。空历史是合法结果，界面显示空状态。
    pub(super) fn transcript_of(
        &self,
        conversation_id: &str,
    ) -> Result<Vec<MessageView>, ClientApiError> {
        Ok(self.page_of(conversation_id, None)?.messages)
    }
}
