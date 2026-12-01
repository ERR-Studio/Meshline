// SPDX-License-Identifier: GPL-3.0-or-later
//! 读路径：一页历史、条数、最后一条的时间、盘上的原始记录数。

use super::view::visible;
use meshline_core::MessageId;

use super::{Entry, History, MAX_PAGE, Page};
use crate::conversation::ConversationRef;
use crate::error::NodeError;

impl History {
    /// 一条消息在**当前可见**历史里的那条记录（被软删除之后就没有了）。
    ///
    /// 直接扫一份日志的全部保留记录，不按页翻：翻页要读完每个文件还多一层游标逻辑，而且中间一页
    /// 出错就会给出「没有这条」的错答案。
    ///
    /// # Errors
    ///
    /// 日志读不出来或盘上的记录损坏时返回错误。
    pub fn find(
        &self,
        conversation: ConversationRef,
        id: MessageId,
    ) -> Result<Option<Entry>, NodeError> {
        self.with_log(conversation, |_, _, log| {
            Ok(visible(log).into_iter().find(|entry| entry.id == id))
        })
    }

    /// 一页历史：只返回游标之后的、未被软删除的消息，由旧到新。
    ///
    /// # Errors
    ///
    /// 日志读不出来或盘上的记录损坏时返回错误；损坏的日志不静默截断。
    pub fn page(
        &self,
        conversation: ConversationRef,
        after: Option<u64>,
        limit: usize,
    ) -> Result<Page, NodeError> {
        let limit = limit.clamp(1, MAX_PAGE);
        self.with_log(conversation, |_, _, log| {
            let visible = visible(log);
            let start = visible.partition_point(|entry| entry.seq <= after.unwrap_or(0));
            let end = start.saturating_add(limit).min(visible.len());
            let slice = visible.get(start..end).unwrap_or_default().to_vec();
            let next = (end < visible.len())
                .then(|| slice.last().map(|entry| entry.seq))
                .flatten();
            Ok(Page {
                entries: slice,
                next,
            })
        })
    }

    /// 一个会话里可见消息的条数。
    ///
    /// # Errors
    ///
    /// 日志读不出来时返回错误。
    pub fn len(&self, conversation: ConversationRef) -> Result<usize, NodeError> {
        self.with_log(conversation, |_, _, log| Ok(visible(log).len()))
    }

    /// 一次会话里最后一条可见消息的时间。
    ///
    /// # Errors
    ///
    /// 日志读不出来时返回错误。
    pub fn last_at(&self, conversation: ConversationRef) -> Result<Option<u64>, NodeError> {
        self.with_log(conversation, |_, _, log| {
            Ok(visible(log).last().map(|entry| entry.sent_at_ms))
        })
    }

    /// 盘上这个会话的记录条数（含被隐藏的与被淘汰前的状态记录）。测试用它核对「记录还在」。
    ///
    /// # Errors
    ///
    /// 日志读不出来时返回错误。
    pub fn raw_records(&self, conversation: ConversationRef) -> Result<usize, NodeError> {
        self.with_log(conversation, |_, _, log| Ok(log.records.len()))
    }
}
