// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话层：混合密钥协商、一对一会话、群组 sender-key 链、Channel 分发。
//!
//! 三种会话共用同一套加密与计数器要求（规格 C-CONV-2），差异只在发布权限：
//! 私聊双方都能发，群组成员各有自己的发送链，Channel 只有所有者能发。

pub mod channel;
pub mod group;
pub mod handshake;
pub mod link;
pub mod message;
pub mod prekey;
pub mod trust;

pub use channel::{
    Channel, ChannelGrant, ChannelId, ChannelKey, ChannelPost, ChannelPublisher, PublishPermit,
};
pub use group::{GroupId, ReceivingChain, SenderKey, SenderKeyDistribution, SenderKeyMessage};
pub use handshake::SessionHello;
pub use link::{Role, Session};
pub use message::SessionMessage;
pub use prekey::PrekeyBundle;
pub use trust::PeerTrust;
