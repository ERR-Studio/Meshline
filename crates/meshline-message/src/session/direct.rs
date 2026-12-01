// SPDX-License-Identifier: GPL-3.0-or-later
//! 私聊发送句柄（规格「会话类型」：私聊双方都能发）。
//!
//! 正文走 `meshline_crypto` 的一对一会话钥匙：按方向与代次分开派生，每条消息带计数器，
//! 重放与乱序在密码学层就被拒绝。句柄只持有一条已建立的会话，不做密钥协商的策略判断。

use meshline_core::IdentityId;
use meshline_crypto::session::PeerTrust;
use meshline_crypto::{IdentityPublic, PrekeyBundle, Session, SessionHello};

use crate::{
    conversation::{Conversation, ConversationKind, Publisher},
    error::MessageError,
};

use super::{Outbound, check_kind};

/// 发起或接受一条会话所需的公开材料。
///
/// 把「我是谁、我用哪台设备、对端是谁、对端的预共享包、对端此刻是否受信」放在一起，
/// 免得发起会话的调用点排出一长串位置参数。
pub struct Handshake<'a> {
    /// 本端身份。
    pub me: &'a IdentityPublic,
    /// 本端设备密钥。
    pub device: &'a meshline_crypto::DeviceKeys,
    /// 对端身份。
    pub peer: &'a IdentityPublic,
    /// 对端的预共享包。
    pub bundle: &'a PrekeyBundle,
    /// 对端的信任视图：联系人邀请、设备登记簿与当前时间。
    pub trust: &'a PeerTrust<'a>,
}

/// 与某个身份的一对一会话发送侧。
pub struct DirectChat {
    conversation: Conversation,
    me: IdentityId,
    peer: IdentityId,
    peer_device: meshline_core::DeviceId,
    session: Session,
}

impl DirectChat {
    /// 绑定一条已经建立的会话。
    ///
    /// # Errors
    ///
    /// 凭证与会话种类不符，或会话不是私聊时返回 [`MessageError::WrongConversationKind`]。
    pub fn new(
        conversation: Conversation,
        publisher: Publisher,
        peer: IdentityId,
        peer_device: meshline_core::DeviceId,
        session: Session,
    ) -> Result<Self, MessageError> {
        check_kind(&conversation, &publisher)?;
        if conversation.kind() != ConversationKind::Direct {
            return Err(MessageError::WrongConversationKind {
                expected: ConversationKind::Direct,
                got: conversation.kind(),
            });
        }
        Ok(Self {
            conversation,
            me: publisher.actor(),
            peer,
            peer_device,
            session,
        })
    }

    /// 发起一条会话：返回本端句柄与要交给对端的 hello（hello 的重传属于上层装配）。
    ///
    /// # Errors
    ///
    /// 对端预共享包验签失败、协商失败或随机源不可用时返回错误。
    pub fn initiate(
        conversation: Conversation,
        publisher: Publisher,
        handshake: &Handshake<'_>,
        issued_at_ms: u64,
    ) -> Result<(Self, SessionHello), MessageError> {
        let (session, hello) = SessionHello::initiate(
            handshake.me,
            handshake.device,
            handshake.bundle,
            handshake.trust,
            issued_at_ms,
        )?;
        let chat = Self::new(
            conversation,
            publisher,
            handshake.peer.id(),
            handshake.device.id(),
            session,
        )?;
        Ok((chat, hello))
    }

    /// 接受一条会话：对端 hello 验签、解封装后得到本端句柄。
    ///
    /// # Errors
    ///
    /// hello 验签或协商失败时返回错误。
    pub fn accept(
        conversation: Conversation,
        publisher: Publisher,
        handshake: &Handshake<'_>,
        hello: &SessionHello,
    ) -> Result<Self, MessageError> {
        let session = hello.accept(handshake.me, handshake.device, handshake.trust)?;
        Self::new(
            conversation,
            publisher,
            handshake.peer.id(),
            handshake.device.id(),
            session,
        )
    }

    /// 对端身份。
    #[must_use]
    pub const fn peer(&self) -> IdentityId {
        self.peer
    }

    /// 会话绑定的对端设备。
    #[must_use]
    pub const fn peer_device(&self) -> meshline_core::DeviceId {
        self.peer_device
    }

    /// 本会话当前的代次，供上层决定何时换钥。
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.session.generation()
    }
}

impl Outbound for DirectChat {
    fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    fn publisher(&self) -> IdentityId {
        self.me
    }

    fn recipients(&self) -> Vec<IdentityId> {
        vec![self.peer]
    }

    fn devices(&self, _book: &crate::port::DeviceBook) -> Vec<meshline_core::DeviceId> {
        vec![self.peer_device]
    }

    fn ciphertext(&mut self, payload: &[u8]) -> Result<Vec<u8>, MessageError> {
        Ok(self.session.encrypt(payload)?.to_bytes())
    }
}

impl super::private::Sealed for DirectChat {}
