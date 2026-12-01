// SPDX-License-Identifier: GPL-3.0-or-later
//! 所有者侧的可复用发布权柄：每次发布现铸一张一次性凭证。
//!
//! [`Channel`] 本身可以被反复使用：把频道与所有者身份借给 [`ChannelPublisher`]，就能按需
//! 铸出任意多张 [`PublishPermit`]。每张凭证绑定频道、纪元、序号和本次专用的随机数，`seal`
//! 消费凭证本身，所以同一份一次性材料用不到第二条消息上，频道密钥也不曾离开频道。
//!
//! 订阅者手里只有频道密钥（来自所有者签名的分发信封），既铸不出凭证，也构造不出发布权柄：
//! 两者都要求交出所有者身份。

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};

use crate::{
    error::{CryptoError, Result},
    identity::Identity,
    seed::random,
    session::channel::post::{ChannelPost, post_associated},
    session::channel::{Channel, ChannelId, NONCE_LEN},
};

/// 所有者侧的发布权柄：借频道与所有者身份，可反复使用。
pub struct ChannelPublisher<'a> {
    channel: &'a Channel,
    owner: &'a Identity,
}

impl<'a> ChannelPublisher<'a> {
    /// 由频道与所有者身份建立发布权柄。
    ///
    /// # Errors
    ///
    /// 交出的身份不是该频道所有者时返回 [`CryptoError::WrongIdentity`]。
    pub fn new(channel: &'a Channel, owner: &'a Identity) -> Result<Self> {
        if channel.owner() != owner.id() {
            return Err(CryptoError::WrongIdentity);
        }
        Ok(Self { channel, owner })
    }

    /// 频道标识。
    #[must_use]
    pub const fn channel_id(&self) -> ChannelId {
        self.channel.id()
    }

    /// 铸一张发布凭证：序号取自频道的发布序列，随机数每次新取。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回错误。
    pub fn permit(&self) -> Result<PublishPermit<'a>> {
        Ok(PublishPermit {
            channel: self.channel,
            owner: self.owner,
            counter: self.channel.next_publish_counter(),
            nonce: random::<NONCE_LEN>()?,
        })
    }

    /// 铸一张凭证并立刻用它封一条消息。
    ///
    /// # Errors
    ///
    /// 随机源不可用或加密失败时返回错误。
    pub fn publish(&self, body: &[u8]) -> Result<ChannelPost> {
        self.permit()?.seal(body)
    }
}

/// 一次性发布凭证：频道、纪元、序号与本次专用的随机数。
///
/// `seal` 按值消费凭证，所以一张凭证只能封一条消息：一次性材料不会被第二条消息复用。
pub struct PublishPermit<'a> {
    channel: &'a Channel,
    owner: &'a Identity,
    counter: u64,
    nonce: [u8; NONCE_LEN],
}

impl PublishPermit<'_> {
    /// 本次发布的序号。
    #[must_use]
    pub const fn counter(&self) -> u64 {
        self.counter
    }

    /// 所属频道。
    #[must_use]
    pub const fn channel_id(&self) -> ChannelId {
        self.channel.id()
    }

    /// 用这张凭证封一条消息；凭证随之消耗。
    ///
    /// # Errors
    ///
    /// 加密失败时返回错误。
    pub fn seal(self, body: &[u8]) -> Result<ChannelPost> {
        let channel = self.channel;
        let associated = post_associated(channel.id(), channel.epoch(), self.counter);
        let ciphertext = XChaCha20Poly1305::new(Key::from_slice(&channel.key().to_bytes()))
            .encrypt(
                XNonce::from_slice(&self.nonce),
                Payload {
                    msg: body,
                    aad: &associated,
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let mut post = ChannelPost::unsigned(
            channel.id(),
            channel.epoch(),
            self.counter,
            self.nonce,
            ciphertext,
            self.owner.id(),
        );
        post.set_signature(self.owner.sign(&post.payload()?));
        Ok(post)
    }
}

impl core::fmt::Debug for ChannelPublisher<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ChannelPublisher")
            .field("channel", &self.channel.id())
            .finish_non_exhaustive()
    }
}

impl core::fmt::Debug for PublishPermit<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PublishPermit")
            .field("channel", &self.channel.id())
            .field("counter", &self.counter)
            .finish_non_exhaustive()
    }
}
