// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话发送侧：三种会话各自的句柄，以及它们共有的 [`Outbound`] 能力。
//!
//! 发布权在三个句柄的构造处落实：每个句柄都要一份 [`crate::Publisher`] 凭证，而凭证只能由
//! [`crate::Conversation::publisher`] 按权限矩阵签发。Channel 的订阅句柄
//! （[`ChannelSubscription`]）**不实现** [`Outbound`]，也没有任何构造发送句柄的入口——
//! 订阅者拿不到发送能力是类型层面的事实，不是运行时判断（规格 C-CONV-3、C-MSG-6）。

pub mod channel;
pub mod direct;
pub mod group;

pub use channel::{ChannelOutlet, ChannelSubscription};
pub use direct::DirectChat;
pub use group::GroupOutlet;

use meshline_core::IdentityId;

use crate::{conversation::Conversation, error::MessageError};

mod private {
    /// 密封 trait：只有本 crate 里的三种发送句柄能实现 [`super::Outbound`]。
    pub trait Sealed {}
}

/// 会话的发送侧能力。
///
/// 实现本身就是「这个身份在这个会话里能发」的证明：类型只在本模块内被实现，外部无法凭空
/// 造出一个发送句柄。三种会话各自负责把正文加密成自己那一种密文。
pub trait Outbound: private::Sealed {
    /// 句柄所属的会话。
    fn conversation(&self) -> &Conversation;

    /// 发布者身份。
    fn publisher(&self) -> IdentityId;

    /// 这条消息必须送达的身份：私聊是对端，群组是成员，Channel 是订阅者。
    fn recipients(&self) -> Vec<IdentityId>;

    /// 这条会话的密文能送给哪些设备。
    ///
    /// 直聊只有一台：会话本身把两**台**设备绑在了一起（hello 的转录绑定），把同一段密文封给
    /// 对端的另一台设备，对方解不开。群组与 Channel 的密文不绑定设备，所以是全部成员设备。
    fn devices(&self, book: &crate::port::DeviceBook) -> Vec<meshline_core::DeviceId>;

    /// 把一段正文加密成该会话自己的密文外壳。
    ///
    /// # Errors
    ///
    /// 密钥预算用尽、协商失败或随机源不可用时返回错误。
    fn ciphertext(&mut self, payload: &[u8]) -> Result<Vec<u8>, MessageError>;
}

/// 校验句柄拿到的凭证与会话种类一致。
fn check_kind(
    conversation: &Conversation,
    publisher: &crate::Publisher,
) -> Result<(), MessageError> {
    if publisher.kind() != conversation.kind() {
        return Err(MessageError::WrongConversationKind {
            expected: publisher.kind(),
            got: conversation.kind(),
        });
    }
    Ok(())
}
