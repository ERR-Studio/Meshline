// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-message
//!
//! 消息微服务：三种会话、三态状态机、软删除与附件引用。对应规格「3. 消息层」「会话类型」
//! 「群组聊天」「消息状态机」。
//!
//! ## 结构
//!
//! - [`conversation`]：三种会话共用的一个模型，成员与发布/管理权限的**唯一**判断表。
//! - [`state`]：三段式状态机，只有两个外部事件能推进它——账本提交与接收方确认。
//! - [`session`]：三种会话各自的发送句柄，发布权由 [`conversation::Publisher`] 凭证承载；
//!   Channel 订阅句柄不实现发送能力，订阅者在类型上就没有发送入口。
//! - [`group`]：增删成员与改群名，一律由群主密钥签名并校验。
//! - [`port`]：`LedgerPort` 与 `BlobPort` 两个接缝，只收密文。
//!
//! ## 隐私顺序
//!
//! 一条消息在离开本 crate 之前先经 `meshline-crypto` 的 [`meshline_crypto::Sealer`] 封好：
//! 正文与信封字段一起进桶，账本与传输只看到[`port::SealedBytes`]。端口签名接不了明文——见
//! [`port::LedgerPort`] 与 [`port::BlobPort`] 的入参类型。服务本身接收本端明文，因为「先校验再加密」
//! 只能在这里做：会话钥匙只能用一次，任何在校验之前加密的实现都会在失败路径上烧掉一把钥匙。
//! 这条边界写在 C-MSG-3 的规则行里，该行按原文改写、**尚待 ratify**（见 `docs/PROJECT-CONSTRAINTS.md`）。
//!
//! ## 这里没有的东西
//!
//! 没有已读状态、没有已读回执、没有服务端撤回或远程擦除：状态只有三个，投递确认报文里只有
//! 消息编号。软删除只改本端可见性并写一条链上墓碑。
//!
//! 群与 Channel 的密钥分发策略（规格 §9 第 9、10 项）不在本 crate：它只消费
//! `meshline-crypto` 给出的 sender-key 链与频道密钥。

pub mod conversation;
pub mod error;
pub mod group;
pub mod port;
pub mod session;
pub mod state;

mod inbox;
mod outbox;
mod seal;
mod service;
mod wire;

pub use conversation::{
    Conversation, ConversationKind, Permission, Publisher, ReceivedScope, Role,
};
pub use error::MessageError;
pub use group::{Group, GroupRecord, ManagementOp};
pub use inbox::{ChannelKeyUpdate, ReceivedMessage};
pub use port::{
    BlobError, BlobPort, DeviceBook, InMemoryBlobStore, InMemoryLedger, LedgerAnchor, LedgerError,
    LedgerPort, LedgerRecord, SealedBytes, TombstoneRecord,
};
pub use service::{Delivery, MessageService, Received};
pub use session::{ChannelOutlet, ChannelSubscription, DirectChat, GroupOutlet, Outbound};
pub use state::{DeliveryConfirmation, LedgerCommit, MessageState, Milestone};
