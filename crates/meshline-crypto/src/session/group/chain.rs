// SPDX-License-Identifier: GPL-3.0-or-later
//! 发送链与接收链：一个发送者一条链，按纪元推进。
//!
//! 链只能单向推进：第 n+1 步的消息钥匙能由第 n 步算出，反向不行。接收方每解开一条就推进
//! 本地链、丢弃旧状态，因此**当前状态读不了更早的消息**（前向保密）；代价是当前链状态会
//! 暴露它之后的消息钥匙，这也是 sender-key 方案的固有性质。纪元用满后换链
//! （[`SenderKey::advance_epoch`]），旧链随即作废。

use alloc::vec::Vec;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{
    device::keys::DeviceKeys,
    error::{CryptoError, Result},
    hash,
    identity::IdentityPublic,
    seed::random,
    session::group::distribution::SenderKeyDistribution,
    session::group::id::GroupId,
    session::group::message::{NONCE_LEN, SenderKeyMessage, associated},
};

/// 单条链在一个纪元内最多签发多少条消息钥匙。
pub const MESSAGES_PER_EPOCH: u32 = 1 << 16;

#[derive(Zeroize, ZeroizeOnDrop)]
pub(crate) struct ChainKey(pub(crate) [u8; 32]);

impl ChainKey {
    fn generate() -> Result<Self> {
        Ok(Self(random::<32>()?))
    }

    pub(crate) fn message_key(&self, index: u32) -> [u8; 32] {
        *hash::digest(
            "meshline.sender_key.message.v1",
            &[&self.0, &index.to_be_bytes()],
        )
        .as_bytes()
    }

    pub(crate) fn advance(&mut self) {
        self.0 = *hash::digest("meshline.sender_key.chain.v1", &[&self.0]).as_bytes();
    }

    fn next_epoch(&self) -> Self {
        Self(*hash::digest("meshline.sender_key.epoch.v1", &[&self.0]).as_bytes())
    }
}

/// 发送方的一条链。
pub struct SenderKey {
    group: GroupId,
    epoch: u32,
    chain: ChainKey,
    index: u32,
}

impl SenderKey {
    /// 建立一个新纪元的链。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回错误。
    pub fn generate(group: GroupId, epoch: u32) -> Result<Self> {
        Ok(Self {
            group,
            epoch,
            chain: ChainKey::generate()?,
            index: 0,
        })
    }

    /// 签发一段分发记录，交给群成员（如何交付由 P4 决定）。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回错误。
    pub fn distribution(
        &self,
        identity: &IdentityPublic,
        device: &DeviceKeys,
        issued_at_ms: u64,
    ) -> Result<SenderKeyDistribution> {
        let mut distribution = SenderKeyDistribution::unsigned(
            self.group,
            self.epoch,
            self.index,
            self.chain.0,
            identity.id(),
            *device.public().descriptor(),
            issued_at_ms,
            random::<16>()?,
        );
        distribution.set_signature(device.sign_challenge(&distribution.payload()));
        Ok(distribution)
    }

    /// 用链上当前这一步加密一条消息，并推进链。
    ///
    /// # Errors
    ///
    /// 本纪元的钥匙用尽时返回 [`CryptoError::RekeyRequired`]（应先
    /// [`Self::advance_epoch`]）；随机源不可用时返回错误。
    pub fn seal(&mut self, plaintext: &[u8]) -> Result<SenderKeyMessage> {
        if self.index >= MESSAGES_PER_EPOCH {
            return Err(CryptoError::RekeyRequired);
        }
        let index = self.index;
        let nonce = random::<NONCE_LEN>()?;
        let key = self.chain.message_key(index);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&key));
        let associated = self.associated(index);
        let ciphertext = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: plaintext,
                    aad: &associated,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        self.chain.advance();
        self.index += 1;
        Ok(SenderKeyMessage::new(
            self.group, self.epoch, index, nonce, ciphertext,
        ))
    }

    /// 推进到下一个纪元：从当前链派生新链，序号归零。
    ///
    /// # Errors
    ///
    /// 纪元号用满时返回 [`CryptoError::RekeyRequired`]。
    pub fn advance_epoch(&mut self) -> Result<()> {
        if self.epoch >= u32::MAX - 1 {
            return Err(CryptoError::RekeyRequired);
        }
        self.chain = self.chain.next_epoch();
        self.epoch += 1;
        self.index = 0;
        Ok(())
    }

    /// 当前纪元。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 本纪元已签发的消息数。
    #[must_use]
    pub const fn messages_in_epoch(&self) -> u32 {
        self.index
    }

    /// 分组标识。
    #[must_use]
    pub const fn group(&self) -> GroupId {
        self.group
    }

    fn associated(&self, index: u32) -> Vec<u8> {
        associated(self.group, self.epoch, index)
    }
}
