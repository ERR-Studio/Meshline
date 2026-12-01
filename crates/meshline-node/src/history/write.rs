// SPDX-License-Identifier: GPL-3.0-or-later
//! 写路径：追加一条消息、记一次状态推进、软删除一条消息。
//!
//! 三种写在盘上都是「追加一条记录」，区别只在记录种类。软删除因此不是删掉消息，而是再写一条
//! 「本端不再展示它」——消息本体与它当时的状态都留在文件里。

use meshline_core::MessageId;
use meshline_message::MessageState;

use crate::conversation::ConversationRef;
use crate::error::NodeError;

use super::{Draft, History, Record, log};

impl History {
    /// 追加一条消息，返回它的游标。
    ///
    /// 按消息编号幂等：同一个编号已经记过就返回它原来的游标，不再写第二条。收件端本来就是幂等的
    /// （传输层会重发），所以重试路径可以放心再记一次而不把同一句话记成两条。
    ///
    /// # Errors
    ///
    /// 日志读不出来、写不进去或淘汰重写失败时返回错误。
    pub fn append(&self, conversation: ConversationRef, draft: Draft) -> Result<u64, NodeError> {
        self.with_log(conversation, |history, key, log| {
            if !log.unsynced {
                if let Some(seq) = log.records.iter().find_map(|record| match record {
                    Record::Message { seq, id, .. } if *id == draft.id => Some(*seq),
                    Record::Message { .. } | Record::Hide { .. } | Record::State { .. } => None,
                }) {
                    return Ok(seq);
                }
            } else {
                // 上一次没落盘：先把整份日志原子重写一遍（含那条只在页缓存里的记录），再往下走。
                // 失败就继续待在这里，这次追加照样报错。
                log::rewrite(
                    history.vault.key(),
                    &history.path_of(conversation),
                    &log.records,
                )?;
                log.unsynced = false;
                // 重发来的正是那条没落盘的：它现在已经在盘上了，再追加一条就是同一句话记两次。
                if let Some(seq) = log.records.iter().find_map(|record| match record {
                    Record::Message { seq, id, .. } if *id == draft.id => Some(*seq),
                    Record::Message { .. } | Record::Hide { .. } | Record::State { .. } => None,
                }) {
                    return Ok(seq);
                }
            }
            let seq = log.next_seq;
            let record = Record::Message {
                seq,
                id: draft.id,
                direction: draft.direction,
                sender: draft.sender,
                sent_at_ms: draft.sent_at_ms,
                state: draft.state,
                body: draft.body,
            };
            if let Err(error) =
                log::append(history.vault.key(), &history.path_of(conversation), &record)
            {
                // 帧可能已经写进文件了（失败的是 fsync）：留一条内存记录免得记成两条，但打上
                // 「没落盘」的标记——重试要重新落盘一次才算数。调用方这次拿到错误，所以没有回确认。
                log.records.push(record);
                log.next_seq = seq + 1;
                log.unsynced = true;
                return Err(error);
            }
            log.records.push(record);
            log.next_seq = seq + 1;
            history.enforce_cap(key, log)?;
            Ok(seq)
        })
    }

    /// 记一次状态推进。状态推进也追加记录，旧记录不改。
    ///
    /// # Errors
    ///
    /// 日志写不进去时返回错误。
    pub fn record_state(
        &self,
        conversation: ConversationRef,
        id: MessageId,
        state: MessageState,
    ) -> Result<(), NodeError> {
        self.with_log(conversation, |history, _, log| {
            let known = log.records.iter().any(|record| match record {
                Record::Message { id: known, .. } => *known == id,
                Record::Hide { .. } | Record::State { .. } => false,
            });
            if !known {
                return Ok(());
            }
            let record = Record::State {
                seq: log.next_seq,
                id,
                state,
            };
            log::append(history.vault.key(), &history.path_of(conversation), &record)?;
            log.records.push(record);
            log.next_seq += 1;
            Ok(())
        })
    }

    /// 软删除：本端不再展示这条消息，记录留在盘上。
    ///
    /// 返回是否真的隐藏了（已经隐藏过或本端没有这条消息时为 `false`）。
    ///
    /// # Errors
    ///
    /// 日志写不进去时返回错误。
    pub fn hide(&self, conversation: ConversationRef, id: MessageId) -> Result<bool, NodeError> {
        self.with_log(conversation, |history, _, log| {
            let hidden = log.records.iter().any(|record| match record {
                Record::Hide { id: hidden, .. } => *hidden == id,
                Record::Message { .. } | Record::State { .. } => false,
            });
            let known = log.records.iter().any(|record| match record {
                Record::Message { id: known, .. } => *known == id,
                Record::Hide { .. } | Record::State { .. } => false,
            });
            if hidden || !known {
                return Ok(false);
            }
            let record = Record::Hide {
                seq: log.next_seq,
                id,
            };
            log::append(history.vault.key(), &history.path_of(conversation), &record)?;
            log.records.push(record);
            log.next_seq += 1;
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests;
