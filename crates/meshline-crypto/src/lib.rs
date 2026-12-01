// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-crypto
//!
//! 身份密钥、设备子密钥、联系人交换、会话密钥与元数据封装。对应规格「好友与身份确认」
//! 「多设备」「6. 安全与隐私」，算法按 ADR-0006：Ed25519 签名、X25519 + ML-KEM-768 混合
//! 密钥协商、XChaCha20-Poly1305、BLAKE3。
//!
//! ## 分层
//!
//! - [`hash`]：BLAKE3 域分隔摘要与 Merkle 树。**只用 `core` + `alloc`**，Substrate runtime
//!   复用同一套类型。
//! - [`identity`] / [`device`]：主密钥、设备子密钥、主密钥签发的授权与吊销记录、登记簿。
//! - [`contact`]：二维码串、短码、确认摘要——线下交换与人工比对。
//! - [`agreement`] / [`session`]：混合密钥协商、会话换钥计数器、sender-key 群钥链、
//!   Channel 分发信封。
//! - [`seal`]：元数据封装（sealed sender、定长桶、粗化时间戳）。
//!
//! ## 这里没有什么
//!
//! 没有网络传输、没有存储、没有消息服务集成（P4 之后）。吊销如何向对端与网络传播
//! （规格 §9#5 后半段）也没有实现：本 crate 只保证「本地已知的吊销立刻生效」，
//! 传播机制由 ADR 定案后接线。

#![cfg_attr(not(feature = "std"), no_std)]
// no_std 构建只对外提供哈希 / Merkle / 记录层，随机与协商实现被 feature 摘掉，
// 因此那些字段与辅助方法在该构建下本来就无人调用。
#![cfg_attr(not(feature = "std"), allow(dead_code, unused_imports))]
#![deny(missing_docs)]

extern crate alloc;

pub mod agreement;
pub mod b32;
pub mod contact;
pub mod device;
pub mod error;
pub mod fingerprint;
pub mod hash;
pub mod identity;
pub mod seed;
pub mod time;
pub mod wire;

#[cfg(feature = "std")]
pub mod seal;
#[cfg(feature = "std")]
pub mod session;

pub use agreement::{AgreementCiphertext, AgreementPublicKey, KeyAgreement, SharedSecret};
pub use contact::{ConfirmationDigest, ContactOffer, ShortCode, ShortCodeBook};
pub use device::{
    DeviceAuthorization, DeviceDescriptor, DeviceKeys, DevicePublicKeys, DeviceRegistry,
    DeviceStatus, Revocation,
};
pub use error::{CryptoError, Result};
pub use fingerprint::Fingerprint;
pub use hash::{Hash, digest};
pub use identity::{Identity, IdentityPublic};
pub use seed::Seed;

#[cfg(feature = "std")]
pub use seal::{EnvelopeFields, MetadataOpener, MetadataSealer, Opener, SealedEnvelope, Sealer};
#[cfg(feature = "std")]
pub use session::{
    Channel, ChannelGrant, ChannelId, ChannelKey, ChannelPost, ChannelPublisher, GroupId,
    PrekeyBundle, PublishPermit, ReceivingChain, Role, SenderKey, SenderKeyDistribution,
    SenderKeyMessage, Session, SessionHello, SessionMessage,
};
