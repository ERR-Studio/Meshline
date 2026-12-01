// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点对外的动作：交换联系人、建会话、发消息、开频道、取附件。
//!
//! 每个动作都走真实实现：消息由 `meshline_message::MessageService` 用真会话钥匙封好，附件由
//! 存储面分片存放，字节由互联网通道送出去。节点自己只负责把材料接对、把地址接对。

mod attachment;
mod channel;
mod contacts;
mod direct;
mod group;
pub(crate) mod history;
mod link;
mod session;
mod shards;
mod subscribe;
