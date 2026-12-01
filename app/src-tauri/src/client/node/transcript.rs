//! 本端会话记录：界面要显示的消息由它给出。
//!
//! 节点不持久化消息历史（`MessageService` 的收件箱与发件箱都在内存里），也不提供「按会话列出消息」
//! 的接口，所以外壳自己留一份：本端发出的每一条、节点推过来收到的每一条。**进程重启后这份记录清零**，
//! 界面据此显示「本次运行以来」。已发消息的状态不缓存在这里作为权威——每次都向节点重新问一遍。

use std::collections::BTreeMap;

use meshline_core::MessageId;

use crate::client::types::MessageView;

/// 一条记录。`node_id` 只有本端发出的消息才有：它的三态可以直接问节点。
pub(super) struct Entry {
    /// 给界面的形状。
    pub(super) message: MessageView,
    /// 节点侧的消息编号。
    pub(super) node_id: Option<MessageId>,
}

/// 按会话分开的本端记录。
#[derive(Default)]
pub(super) struct Transcript {
    by_conversation: BTreeMap<String, Vec<Entry>>,
}

impl Transcript {
    /// 记下一条消息。发出与收到走同一个入口，`node_id` 决定它能否被节点追问状态。
    pub(super) fn record(&mut self, message: MessageView, node_id: Option<MessageId>) {
        self.by_conversation
            .entry(message.conversation_id.clone())
            .or_default()
            .push(Entry { message, node_id });
    }

    /// 某个会话的记录，按时间升序。
    pub(super) fn messages(&self, conversation_id: &str) -> Vec<MessageView> {
        self.by_conversation
            .get(conversation_id)
            .map(|entries| entries.iter().map(|entry| entry.message.clone()).collect())
            .unwrap_or_default()
    }

    /// 某个会话的记录，可改状态。
    pub(super) fn entries_mut(&mut self, conversation_id: &str) -> &mut [Entry] {
        self.by_conversation
            .get_mut(conversation_id)
            .map(Vec::as_mut_slice)
            .unwrap_or(&mut [])
    }

    /// 某条消息属于哪个会话。收到状态推进时要按消息编号找回会话。
    pub(super) fn conversation_of(&self, id: &MessageId) -> Option<String> {
        self.by_conversation
            .iter()
            .find(|(_, entries)| {
                entries
                    .iter()
                    .any(|entry| entry.node_id.is_some_and(|known| known == *id))
            })
            .map(|(conversation, _)| conversation.clone())
    }

    /// 某个会话最后一条消息的时间。
    pub(super) fn last_at(&self, conversation_id: &str) -> Option<u64> {
        self.by_conversation
            .get(conversation_id)
            .and_then(|entries| entries.last())
            .map(|entry| entry.message.sent_at_ms)
    }
}
