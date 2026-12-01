// SPDX-License-Identifier: GPL-3.0-or-later
//! 群组密钥原语：每个发送者一条 sender-key 链。
//!
//! 群密钥如何分发到成员、增删成员后如何处理既有密钥，仍是规格 §9#9 的待决问题；本模块只
//! 提供「一个发送者一条链 + 带签名的分发记录」这套原语，不做成员管理策略。

pub mod chain;
pub mod distribution;
pub mod id;
pub mod message;
pub mod receiving;

pub use chain::{MESSAGES_PER_EPOCH, SenderKey};
pub use distribution::SenderKeyDistribution;
pub use id::GroupId;
pub use message::SenderKeyMessage;
pub use receiving::ReceivingChain;
