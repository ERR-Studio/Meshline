// SPDX-License-Identifier: GPL-3.0-or-later
//! 签名分发记录：把某个发送者的链起点交给接收方。
//!
//! 分发记录由发送设备签名，含分组、纪元、链钥匙与已推进到的序号。它怎么送到成员手上
//! （以及增删成员后如何换钥）属于规格 §9#9 的待决问题，本模块只定义这条记录的形状。

use alloc::vec::Vec;

use meshline_core::IdentityId;

use crate::{
    device::descriptor::DeviceDescriptor,
    error::{CryptoError, Result},
    session::group::id::GroupId,
    wire::{Reader, Writer},
};

/// 一次签名分发记录：把某个发送者的链起点交给接收方。
#[derive(Clone, PartialEq, Eq)]
pub struct SenderKeyDistribution {
    group: GroupId,
    epoch: u32,
    index: u32,
    chain: [u8; 32],
    identity: IdentityId,
    device: DeviceDescriptor,
    issued_at_ms: u64,
    nonce: [u8; 16],
    signature: [u8; 64],
}

impl SenderKeyDistribution {
    /// 组装一份尚未签名的分发记录。
    // 一条线上记录本身就是这些字段的完整清单，拆成构造器参数对象只会多一层噪音。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn unsigned(
        group: GroupId,
        epoch: u32,
        index: u32,
        chain: [u8; 32],
        identity: IdentityId,
        device: DeviceDescriptor,
        issued_at_ms: u64,
        nonce: [u8; 16],
    ) -> Self {
        Self {
            group,
            epoch,
            index,
            chain,
            identity,
            device,
            issued_at_ms,
            nonce,
            signature: [0u8; 64],
        }
    }

    /// 写入签名。
    pub(crate) fn set_signature(&mut self, signature: [u8; 64]) {
        self.signature = signature;
    }

    /// 待签名的规范编码。
    pub(crate) fn payload(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(1);
        writer.raw(self.group.as_bytes());
        writer.u32(self.epoch);
        writer.u32(self.index);
        writer.raw(&self.chain);
        writer.raw(self.identity.as_bytes());
        writer.raw(self.device.signing_bytes());
        writer.raw(self.device.agreement_bytes());
        writer.raw(self.device.kem_digest_bytes());
        writer.u64(self.issued_at_ms);
        writer.raw(&self.nonce);
        writer.finish()
    }

    /// 校验签名；`sender` 必须是本端认定的该群成员设备。
    ///
    /// # Errors
    ///
    /// 桌面里的设备不是 `sender` 时返回 [`CryptoError::IdentityMismatch`]；签名不符返回
    /// [`CryptoError::InvalidSignature`]。
    pub fn verify(&self, sender: &DeviceDescriptor) -> Result<()> {
        if self.device.id() != sender.id() {
            return Err(CryptoError::IdentityMismatch {
                what: "distribution is not signed by the expected device",
            });
        }
        sender.verify(&self.payload(), &self.signature)
    }

    /// 链钥匙字节。
    pub(crate) const fn chain_key(&self) -> [u8; 32] {
        self.chain
    }

    /// 对应的分组。
    #[must_use]
    pub const fn group(&self) -> GroupId {
        self.group
    }

    /// 纪元号。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 分发时链已经推进到的序号。
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// 全量线格式（含签名），便于经任意通道转交。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.payload();
        bytes.extend_from_slice(&self.signature);
        bytes
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 版本未知或长度不足时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("distribution version")?;
        if version != 1 {
            return Err(CryptoError::UnknownVersion { version });
        }
        let group = GroupId::from_bytes(reader.array("group")?);
        let epoch = reader.u32("epoch")?;
        let index = reader.u32("index")?;
        let chain = reader.array("chain key")?;
        let identity = IdentityId::from_bytes(reader.array("identity")?);
        let signing = reader.array("device signing key")?;
        let agreement = reader.array("device agreement key")?;
        let kem = reader.array("device kem digest")?;
        let issued_at_ms = reader.u64("issued at")?;
        let nonce = reader.array("nonce")?;
        let signature = reader.array("signature")?;
        reader.finish()?;
        Ok(Self {
            group,
            epoch,
            index,
            chain,
            identity,
            device: DeviceDescriptor::from_bytes(signing, agreement, kem),
            issued_at_ms,
            nonce,
            signature,
        })
    }
}

impl core::fmt::Debug for SenderKeyDistribution {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SenderKeyDistribution")
            .field("group", &self.group)
            .field("epoch", &self.epoch)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}
