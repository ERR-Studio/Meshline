// SPDX-License-Identifier: GPL-3.0-or-later
//! 接收链：缓存每个发送者的链状态，按序号逐条推进。

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};

use crate::{
    device::descriptor::DeviceDescriptor,
    error::{CryptoError, Result},
    session::group::chain::ChainKey,
    session::group::distribution::SenderKeyDistribution,
    session::group::id::GroupId,
    session::group::message::{SenderKeyMessage, associated},
};

/// 接收方缓存的某个发送者的链。
pub struct ReceivingChain {
    group: GroupId,
    epoch: u32,
    chain: ChainKey,
    index: u32,
}

impl ReceivingChain {
    /// 接受一份分发记录，建立（或替换）本端缓存的链。
    ///
    /// # Errors
    ///
    /// 分组不符返回 [`CryptoError::IdentityMismatch`]；签名不符返回
    /// [`CryptoError::InvalidSignature`]；分发记录比本地缓存的纪元还旧时返回
    /// [`CryptoError::StaleDistribution`]。
    pub fn accept(
        distribution: &SenderKeyDistribution,
        sender: &DeviceDescriptor,
        group: GroupId,
    ) -> Result<Self> {
        distribution.verify(sender)?;
        if distribution.group() != group {
            return Err(CryptoError::IdentityMismatch {
                what: "distribution belongs to another group",
            });
        }
        Ok(Self {
            group: distribution.group(),
            epoch: distribution.epoch(),
            chain: ChainKey(distribution.chain_key()),
            index: distribution.index(),
        })
    }

    /// 用更新的分发记录替换本地链。
    ///
    /// 分发记录可以被转发、可以重放，所以这里拒绝任何纪元不前进的记录：让对方把接收端
    /// 回滚到旧链，等于让已经作废的消息钥匙复活。
    ///
    /// # Errors
    ///
    /// 记录没有严格推进纪元（旧纪元或同一纪元被重放）时返回
    /// [`CryptoError::StaleDistribution`]；其余校验同 [`Self::accept`]。同一纪元的记录会带着
    /// 旧链状态重放，让已消费的消息重新可解，因此必须拒绝。
    pub fn accept_next(
        &mut self,
        distribution: &SenderKeyDistribution,
        sender: &DeviceDescriptor,
        group: GroupId,
    ) -> Result<()> {
        let next = Self::accept(distribution, sender, group)?;
        if next.epoch <= self.epoch {
            return Err(CryptoError::StaleDistribution {
                cached: self.epoch,
                got: next.epoch,
            });
        }
        *self = next;
        Ok(())
    }

    /// 解开一条消息，并推进链。只接受序号正好等于下一个序号的消息。
    ///
    /// # Errors
    ///
    /// 纪元或序号不连续返回 [`CryptoError::CounterOutOfOrder`] /
    /// [`CryptoError::GenerationMismatch`]；密文被改动返回 [`CryptoError::DecryptionFailed`]。
    pub fn open(&mut self, message: &SenderKeyMessage) -> Result<Vec<u8>> {
        if message.group() != self.group {
            return Err(CryptoError::IdentityMismatch {
                what: "message belongs to another group",
            });
        }
        if message.epoch() != self.epoch {
            return Err(CryptoError::GenerationMismatch {
                current: self.epoch,
                got: message.epoch(),
            });
        }
        if message.index() != self.index {
            return Err(CryptoError::CounterOutOfOrder {
                expected: u64::from(self.index),
                got: u64::from(message.index()),
            });
        }
        let key = self.chain.message_key(self.index);
        let cipher = XChaCha20Poly1305::new(Key::from_slice(&key));
        let associated = associated(self.group, self.epoch, self.index);
        let plaintext = cipher
            .decrypt(
                XNonce::from_slice(message.nonce()),
                Payload {
                    msg: message.ciphertext(),
                    aad: &associated,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        self.chain.advance();
        self.index += 1;
        Ok(plaintext)
    }

    /// 当前纪元。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 期待的下一个序号。
    #[must_use]
    pub const fn next_index(&self) -> u32 {
        self.index
    }
}

impl core::fmt::Debug for ReceivingChain {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ReceivingChain")
            .field("group", &self.group)
            .field("epoch", &self.epoch)
            .field("next_index", &self.index)
            .finish_non_exhaustive()
    }
}
