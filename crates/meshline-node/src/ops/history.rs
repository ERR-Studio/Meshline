// SPDX-License-Identifier: GPL-3.0-or-later
//! 历史：往落盘日志里记一条、按游标翻页、软删除本端隐藏。
//!
//! 历史是节点自己的事情，界面只通过 [`Node::history_page`] 读它。记录发生在两处：本端发出并上链
//! 之后（状态按那一刻的三态写），以及入站报文被受理之后（到达本端即「已投递」，不代表已读）。
//!
//! 状态推进也追加记录：一条消息从「已上链待投递」走到「已投递」之后重启节点，读回的状态必须还
//! 是新的那个。发送记录只记住最近 [`TRACKED_SENDS`] 条消息落在哪个会话，够覆盖一次会话的状态推进，
//! 又不至于让这张表无限长。

use std::collections::{BTreeMap, VecDeque};

use meshline_core::MessageId;
use meshline_message::{MessageState, ReceivedMessage, ReceivedScope};

use crate::conversation::ConversationRef;
use crate::error::NodeError;
use crate::history::{Direction, Draft, Entry, Page};
use crate::node::{Node, now_ms};

/// 记住最近多少条本端发出的消息属于哪个会话。
const TRACKED_SENDS: usize = 4_096;

/// 本端发出、还没走完状态机的消息：编号 → 会话。
#[derive(Default)]
pub(crate) struct SentIndex {
    places: BTreeMap<MessageId, ConversationRef>,
    order: VecDeque<MessageId>,
}

impl SentIndex {
    fn remember(&mut self, id: MessageId, conversation: ConversationRef) {
        if self.places.insert(id, conversation).is_none() {
            self.order.push_back(id);
        }
        while self.order.len() > TRACKED_SENDS {
            if let Some(evicted) = self.order.pop_front() {
                self.places.remove(&evicted);
            }
        }
    }

    fn find(&self, id: &MessageId) -> Option<ConversationRef> {
        self.places.get(id).copied()
    }
}

impl Node {
    /// 一个会话的历史，从 `after` 之后由旧到新取一页。
    ///
    /// `after` 为空表示从头取；一页没取完时 [`Page::next`] 给出下一页的游标。游标是本文件内的
    /// 单调序号：同一条消息的游标永远不变，新写入的消息排在它后面，所以翻页不会重复也不会跳过。
    ///
    /// # Errors
    ///
    /// 日志读不出来、或盘上的记录损坏时返回错误。
    pub async fn history_page(
        &self,
        conversation: ConversationRef,
        after: Option<u64>,
        limit: usize,
    ) -> Result<Page, NodeError> {
        self.history.page(conversation, after, limit)
    }

    /// 本地软删除一条消息：链上留墓碑，本端不再展示，记录留在历史文件里。
    ///
    /// # Errors
    ///
    /// 消息不在本端、账本拒绝墓碑或日志写不进去时返回错误。
    pub async fn soft_delete(
        &self,
        conversation: ConversationRef,
        id: MessageId,
    ) -> Result<bool, NodeError> {
        let mut service = self.message.lock().await;
        service.soft_delete(&id)?;
        drop(service);
        self.history.hide(conversation, id)
    }

    /// 一条本端发出的消息落在哪个会话。状态推进事件只带消息编号，界面靠它找回会话。
    pub async fn message_conversation(&self, id: MessageId) -> Option<ConversationRef> {
        self.sent.lock().ok().and_then(|sent| sent.find(&id))
    }

    /// 一条消息在历史里的位置（测试与界面核对用）。
    ///
    /// # Errors
    ///
    /// 日志读不出来时返回错误。
    pub async fn history_entry(
        &self,
        conversation: ConversationRef,
        id: MessageId,
    ) -> Result<Option<Entry>, NodeError> {
        // 扫全部保留记录，不是只翻第一页：游标是日志序号，老消息的位置可能在几十页之外。
        // `tests/history_lookup.rs` 用 205 条消息守住这一点——它会在这个函数退回「只翻第一页」时失败。
        self.history.find(conversation, id)
    }

    pub(crate) fn remember_sent(&self, id: MessageId, conversation: ConversationRef) {
        if let Ok(mut sent) = self.sent.lock() {
            sent.remember(id, conversation);
        }
    }

    /// 把一条本端消息记进历史，状态取当前的三态。
    pub(crate) fn record_outbound(
        &self,
        id: MessageId,
        conversation: ConversationRef,
        body: &[u8],
    ) {
        let state = self.sent_state(id);
        let draft = Draft {
            id,
            direction: Direction::Outbound,
            sender: self.identity(),
            sent_at_ms: now_ms(),
            state,
            body: body.to_vec(),
        };
        if let Err(error) = self.history.append(conversation, draft) {
            self.log(
                crate::config::LogLevel::Warn,
                &format!("could not record an outbound message: {error}"),
            );
        }
    }

    /// 把一条收到的消息记进历史。到达本端就是「已投递」，不代表已读。
    ///
    /// 失败要往上抛：没落盘的消息不能回确认，否则发送方以为本端收下了，而本端重启之后它就不存在了。
    /// 重发会走收件端的重复分支，那时再记一次（按编号幂等）。
    ///
    /// # Errors
    ///
    /// 历史写不进去时返回错误。
    pub(crate) fn record_inbound(&self, message: &ReceivedMessage) -> Result<(), NodeError> {
        let conversation = conversation_of(message);
        let draft = Draft {
            id: message.id(),
            direction: Direction::Inbound,
            sender: message.sender(),
            sent_at_ms: now_ms(),
            state: MessageState::Delivered,
            body: message.body().to_vec(),
        };
        let recorded = self.history.append(conversation, draft);
        if let Err(error) = &recorded {
            self.log(
                crate::config::LogLevel::Error,
                &format!("could not record an inbound message: {error}"),
            );
        }
        recorded.map(|_seq| ())
    }

    /// 记一次状态推进。只有本端发出、而且落在历史里的消息才有这一步。
    pub(crate) fn record_advance(&self, id: MessageId, state: MessageState) {
        let conversation = self.sent.lock().ok().and_then(|sent| sent.find(&id));
        let Some(conversation) = conversation else {
            return;
        };
        if let Err(error) = self.history.record_state(conversation, id, state) {
            self.log(
                crate::config::LogLevel::Warn,
                &format!("could not record a message state advance: {error}"),
            );
        }
    }

    /// 一次会话最后一条可见消息的时间。
    pub fn history_last_at(&self, conversation: ConversationRef) -> Option<u64> {
        self.history.last_at(conversation).ok().flatten()
    }

    /// 一次会话可见消息的条数。
    pub fn history_len(&self, conversation: ConversationRef) -> usize {
        self.history.len(conversation).unwrap_or(0)
    }

    fn sent_state(&self, id: MessageId) -> MessageState {
        self.message
            .try_lock()
            .ok()
            .and_then(|service| service.state(&id).ok())
            .unwrap_or(MessageState::LocalPendingChain)
    }
}

/// 一条收到的消息属于哪个会话。
pub(crate) fn conversation_of(message: &ReceivedMessage) -> ConversationRef {
    match message.scope() {
        ReceivedScope::Direct => ConversationRef::Direct(message.sender()),
        ReceivedScope::Group(group) => ConversationRef::Group(group),
        ReceivedScope::Channel(channel) => ConversationRef::Channel(channel),
    }
}
