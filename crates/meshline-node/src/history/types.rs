// SPDX-License-Identifier: GPL-3.0-or-later
//! 历史对外的三个形状：写进去的一条、读出来的一条、一页。

use meshline_core::{IdentityId, MessageId};
use meshline_message::MessageState;

use super::Direction;

/// 要写进历史的一条消息。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Draft {
    /// 消息编号。
    pub id: MessageId,
    /// 本端发出的还是收到的。
    pub direction: Direction,
    /// 发送方身份。
    pub sender: IdentityId,
    /// 创建时间（毫秒）。
    pub sent_at_ms: u64,
    /// 写入时的状态。
    pub state: MessageState,
    /// 正文。
    pub body: Vec<u8>,
}

/// 历史里的一条可见消息。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    /// 游标：本文件内的单调序号，分页用它。
    pub seq: u64,
    /// 消息编号。
    pub id: MessageId,
    /// 本端发出的还是收到的。
    pub direction: Direction,
    /// 发送方身份。
    pub sender: IdentityId,
    /// 创建时间（毫秒）。
    pub sent_at_ms: u64,
    /// 当前状态（以最后一条状态记录为准）。
    pub state: MessageState,
    /// 正文。
    pub body: Vec<u8>,
}

/// 一页历史。`next` 非空说明还有更晚的记录，把它当 `after` 传回来就是下一页。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Page {
    /// 这一页的消息，按写入顺序由旧到新。
    pub entries: Vec<Entry>,
    /// 下一页的游标。
    pub next: Option<u64>,
}
