//! Channel 原语：所有者持有频道密钥，只有所有者能发布。
//!
//! Channel 与群组共用同一套加密要求，差别只在发布权限（规格 C-CONV-3）：这里没有「订阅者
//! 发送」的入口，订阅者拿到的只有解密能力。
//!
//! - 频道标识由所有者身份与频道名派生；同名不同所有者的频道不会撞在一起。
//! - 分发信封（[`ChannelGrant`]）由所有者身份钥匙签名，里面用订阅者设备的协商公钥做一次
//!   混合封装，再把频道密钥包起来。密钥不经过任何服务器（C-CONV-4）。
//! - 每条频道消息（[`ChannelPost`]）同样由所有者身份钥匙签名，正文用频道密钥加密。

use core::cell::Cell;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use meshline_core::IdentityId;

pub mod grant;
pub mod id;
pub mod key;
pub mod post;
pub mod publish;

use crate::{
    agreement::KeyAgreement,
    device::keys::DeviceKeys,
    device::public::DevicePublicKeys,
    error::{CryptoError, Result},
    identity::{Identity, IdentityPublic},
    seed::random,
    session::channel::grant::{grant_transcript, wrap_key},
};

/// 随机数宽度。
pub const NONCE_LEN: usize = 24;

pub use grant::ChannelGrant;
pub use id::ChannelId;
pub use key::ChannelKey;
pub use post::ChannelPost;
pub use publish::{ChannelPublisher, PublishPermit};

/// 所有者侧的频道状态。
///
/// 频道可以被反复发布：每次发布由 [`Channel::publisher`] 铸一张一次性凭证，序号由频道自己的
/// 发布序列发放，因此多张凭证、多个句柄混用也不会重号。
pub struct Channel {
    id: ChannelId,
    owner: IdentityId,
    epoch: u32,
    key: ChannelKey,
    published: Cell<u64>,
}

impl Channel {
    /// 建立频道并生成频道密钥。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回错误。
    pub fn create(owner: &IdentityPublic, name: &str) -> Result<Self> {
        Ok(Self {
            id: ChannelId::derive(owner, name),
            owner: owner.id(),
            epoch: 0,
            key: ChannelKey::generate()?,
            published: Cell::new(0),
        })
    }

    /// 频道标识。
    #[must_use]
    pub const fn id(&self) -> ChannelId {
        self.id
    }

    /// 频道所有者。
    #[must_use]
    pub const fn owner(&self) -> IdentityId {
        self.owner
    }

    /// 本端持有的频道密钥（所有者侧备份或重新分发时使用）。
    #[must_use]
    pub const fn key(&self) -> &ChannelKey {
        &self.key
    }

    /// 当前纪元。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 给一台订阅者设备签发分发信封。
    ///
    /// # Errors
    ///
    /// 协商失败或随机源不可用时返回错误。
    pub fn grant(
        &self,
        owner: &Identity,
        owner_device: &DeviceKeys,
        subscriber: &DevicePublicKeys,
    ) -> Result<ChannelGrant> {
        let transcript = grant_transcript(self.id, self.epoch, subscriber.id());
        let (ciphertext, shared) =
            owner_device.encapsulate(&subscriber.agreement_public(), &transcript)?;
        let wrap_key = wrap_key(&shared, self.id, self.epoch, subscriber.id());
        let nonce = random::<NONCE_LEN>()?;
        let wrapped = XChaCha20Poly1305::new(Key::from_slice(wrap_key.as_slice()))
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: self.key.to_bytes().as_slice(),
                    aad: &grant_transcript(self.id, self.epoch, subscriber.id()),
                },
            )
            .map_err(|_| CryptoError::DecryptionFailed)?;
        let mut grant = ChannelGrant::unsigned(
            self.id,
            self.epoch,
            *subscriber.descriptor(),
            owner.id(),
            ciphertext,
            nonce,
            wrapped,
        );
        grant.set_signature(owner.sign(&grant.payload()?));
        Ok(grant)
    }

    /// 发布一条消息。
    ///
    /// 等价于 [`Channel::publisher`] 后立刻铸凭证并封一条；需要自己掌序号时用那两个方法。
    ///
    /// # Errors
    ///
    /// 交出的身份不是所有者、随机源不可用或加密失败时返回错误。
    pub fn post(&self, owner: &Identity, body: &[u8]) -> Result<ChannelPost> {
        self.publisher(owner)?.publish(body)
    }

    /// 取下发布权柄：可反复铸一次性凭证，因此一个频道能发布任意多条消息。
    ///
    /// # Errors
    ///
    /// 交出的身份不是该频道所有者时返回 [`CryptoError::WrongIdentity`]。
    pub fn publisher<'a>(&'a self, owner: &'a Identity) -> Result<ChannelPublisher<'a>> {
        ChannelPublisher::new(self, owner)
    }

    /// 发布序列的下一个序号。
    pub(crate) fn next_publish_counter(&self) -> u64 {
        let counter = self.published.get();
        self.published.set(counter + 1);
        counter
    }
}

impl core::fmt::Debug for Channel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Channel")
            .field("id", &self.id)
            .field("epoch", &self.epoch)
            .finish_non_exhaustive()
    }
}
