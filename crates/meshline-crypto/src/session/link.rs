// SPDX-License-Identifier: GPL-3.0-or-later
//! 一对一会话：XChaCha20-Poly1305 加密报文，明确的换钥计数器。
//!
//! 会话密钥从混合协商的共享秘密派生，按方向（发起方 → 接收方 / 反向）与**代次**分成两条
//! 独立的钥匙。每把钥匙只服务有限条消息：计数到 [`MESSAGES_PER_GENERATION`] 就拒绝继续
//! 加密，双方各自递增代次后重新派生——这就是「显式换钥计数器」，不是靠时间或猜。
//!
//! 每条消息的计数器写进 AEAD 的附加数据，接收端只接受连续的下一个值：丢包与重放都表现为
//! 计数器不连续，而不是静默接受。

use alloc::vec::Vec;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{
    agreement::SharedSecret,
    error::{CryptoError, Result},
    hash,
    seed::random,
    session::message::{NONCE_LEN, SessionMessage, associated_data},
};

/// 单把钥匙可加密的消息条数上限。
pub const MESSAGES_PER_GENERATION: u64 = 1 << 20;

/// 会话中的角色，决定谁是发起方、谁用哪一条钥匙。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// 发起方：发出 hello、先发消息。
    Initiator,
    /// 接收方。
    Responder,
}

impl Role {
    const fn outbound_label(self) -> &'static str {
        match self {
            Self::Initiator => "meshline.session.i2r.v1",
            Self::Responder => "meshline.session.r2i.v1",
        }
    }

    const fn inbound_label(self) -> &'static str {
        match self {
            Self::Initiator => "meshline.session.r2i.v1",
            Self::Responder => "meshline.session.i2r.v1",
        }
    }

    const fn outbound_tag(self) -> u8 {
        match self {
            Self::Initiator => 1,
            Self::Responder => 2,
        }
    }

    const fn inbound_tag(self) -> u8 {
        self.outbound_tag() % 2 + 1
    }
}

/// 会话根密钥，drop 时清零。
#[derive(Zeroize, ZeroizeOnDrop)]
struct RootKey([u8; 32]);

/// 一条已建立的会话。
pub struct Session {
    root: RootKey,
    role: Role,
    generation: u32,
    send_counter: u64,
    recv_counter: u64,
}

impl Session {
    /// 由共享秘密与转录绑定值派生会话。
    pub(crate) fn derive(shared: &SharedSecret, transcript: &[u8], role: Role) -> Self {
        let root = hash::digest("meshline.session.root.v1", &[shared.as_bytes(), transcript]);
        Self {
            root: RootKey(*root.as_bytes()),
            role,
            generation: 0,
            send_counter: 0,
            recv_counter: 0,
        }
    }

    fn cipher(&self, direction: &'static str, generation: u32) -> Result<XChaCha20Poly1305> {
        let key = hash::digest(
            "meshline.session.key.v1",
            &[
                &self.root.0,
                direction.as_bytes(),
                &generation.to_be_bytes(),
            ],
        );
        XChaCha20Poly1305::new_from_slice(key.as_bytes()).map_err(|_| CryptoError::DecryptionFailed)
    }

    /// 加密一条消息。
    ///
    /// # Errors
    ///
    /// 本代次的消息预算用尽时返回 [`CryptoError::RekeyRequired`]；随机源不可用时返回错误。
    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<SessionMessage> {
        if self.send_counter >= MESSAGES_PER_GENERATION {
            return Err(CryptoError::RekeyRequired);
        }
        let counter = self.send_counter;
        let nonce = random::<NONCE_LEN>()?;
        let cipher = self.cipher(self.role.outbound_label(), self.generation)?;
        let associated = associated_data(self.generation, counter, self.role.outbound_tag());
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: &associated,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        self.send_counter += 1;
        Ok(SessionMessage::new(
            self.generation,
            counter,
            nonce,
            ciphertext,
        ))
    }

    /// 解开一条消息；计数必须正好是自己期待的下一个值。
    ///
    /// # Errors
    ///
    /// 代次不符返回 [`CryptoError::GenerationMismatch`]；计数器不连续返回
    /// [`CryptoError::CounterOutOfOrder`]；密文被改动返回 [`CryptoError::DecryptionFailed`]。
    pub fn decrypt(&mut self, message: &SessionMessage) -> Result<Vec<u8>> {
        if message.generation() != self.generation {
            return Err(CryptoError::GenerationMismatch {
                current: self.generation,
                got: message.generation(),
            });
        }
        if message.counter() != self.recv_counter {
            return Err(CryptoError::CounterOutOfOrder {
                expected: self.recv_counter,
                got: message.counter(),
            });
        }
        let cipher = self.cipher(self.role.inbound_label(), self.generation)?;
        let associated =
            associated_data(self.generation, message.counter(), self.role.inbound_tag());
        let plaintext = cipher
            .decrypt(
                XNonce::from_slice(message.nonce()),
                Payload {
                    msg: message.ciphertext(),
                    aad: &associated,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        self.recv_counter += 1;
        Ok(plaintext)
    }

    /// 本代次是否已经该换钥了。调用方在两侧各调一次 [`Self::rekey`]。
    #[must_use]
    pub const fn should_rekey(&self) -> bool {
        self.send_counter >= MESSAGES_PER_GENERATION - REKEY_MARGIN
    }

    /// 递增代次；两侧都做这一步之后，计数器从零开始。
    ///
    /// # Errors
    ///
    /// 代次已经用满时返回 [`CryptoError::RekeyRequired`]。
    pub fn rekey(&mut self) -> Result<()> {
        if self.generation >= u32::MAX - 1 {
            return Err(CryptoError::RekeyRequired);
        }
        self.generation += 1;
        self.send_counter = 0;
        self.recv_counter = 0;
        Ok(())
    }

    /// 当前代次。
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }

    /// 本代次已发出的消息数。
    #[must_use]
    pub const fn messages_sent(&self) -> u64 {
        self.send_counter
    }

    /// 本代次已收到的消息数。
    #[must_use]
    pub const fn messages_received(&self) -> u64 {
        self.recv_counter
    }

    /// 由会话根密钥派生的封装密钥，供 [`crate::seal`] 使用。
    ///
    /// 两侧拿到的值相同；它只用于同一对设备之间的信封封装，与收发方向的会话钥匙分开。
    #[must_use]
    pub fn sealing_secret(&self) -> crate::agreement::SharedSecret {
        let digest = hash::digest("meshline.session.sealing.v1", &[&self.root.0]);
        crate::agreement::SharedSecret::from_bytes(*digest.as_bytes())
    }

    /// 本会话的角色。
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }
}

impl core::fmt::Debug for Session {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Session")
            .field("role", &self.role)
            .field("generation", &self.generation)
            .field("messages_sent", &self.send_counter)
            .field("messages_received", &self.recv_counter)
            .finish_non_exhaustive()
    }
}

/// 提前多少条消息提示调用方换钥。
const REKEY_MARGIN: u64 = 4096;
