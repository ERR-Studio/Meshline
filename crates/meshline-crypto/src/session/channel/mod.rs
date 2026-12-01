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
///
/// # 纪元（epoch）与重建
///
/// 纪元标识**第几代频道钥匙**：新建是 0，所有者用同一个名字重建频道时（[`Channel::recreate`]）
/// 频道标识不变、纪元前进一格、钥匙重新生成。纪元随每份分发信封与每条频道消息走线，因此接收端
/// 分得出「新一代的分发」与「重发的旧分发」：后者会被丢掉，不能盖掉前面的那把钥匙。
///
/// **`owner_root` 标识频道，纪元标识钥匙。** 重建只换钥匙，不碰 `owner_root`：抬纪元与轮换根是
/// 两件事，后者会让既有订阅者的关系全部作废、把一次例行重建变成重新邀请——那是另一个决定，
/// 要走自己的 ADR。所以读到一次抬纪元，不要理解成一次轮换。
///
/// **重建不是阶梯上的一步。** 阶梯（ADR-0010 第 2 节）只保证持有 `K_e` 的订阅者能自己沿
/// `step` 推出 `K_{e+1}`；重建给出的是重新生成的一把，推不出来。所以要跟上一次重建，订阅者必须
/// **重新收到一份分发信封**（[`Channel::grant`]）。收不到的话，它手里仍是上一代的钥匙：此后这个
/// 频道上的每条消息都在新钥匙下封、并且带着新纪元，订阅者既解不开，也会因为纪元不符被
/// [`ChannelPost::read`] 拒掉——直到新的分发到达为止。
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
        Self::at_epoch(owner, name, 0)
    }

    /// 用同一个名字重建频道：标识不变，纪元前进一格，钥匙重新生成。
    ///
    /// `previous_epoch` 是这个频道此前停在哪一代——所有者从自己的记录里取，没记过就是 0（旧版本
    /// 的频道记录没有纪元，它们都属于第 0 代）。重建换掉整把钥匙，而不是沿阶梯推一格，所以订阅者
    /// 必须重新收到一份分发信封；见 [`Channel`] 的说明。
    ///
    /// # Errors
    ///
    /// 上一纪元已是 `u32::MAX`（[`CryptoError::EpochExhausted`]）或随机源不可用时返回错误。
    pub fn recreate(owner: &IdentityPublic, name: &str, previous_epoch: u32) -> Result<Self> {
        let epoch = previous_epoch
            .checked_add(1)
            .ok_or(CryptoError::EpochExhausted)?;
        Self::at_epoch(owner, name, epoch)
    }

    fn at_epoch(owner: &IdentityPublic, name: &str, epoch: u32) -> Result<Self> {
        Ok(Self {
            id: ChannelId::derive(owner, name),
            owner: owner.id(),
            epoch,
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
