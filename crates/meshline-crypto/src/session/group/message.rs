// SPDX-License-Identifier: GPL-3.0-or-later
//! 群消息的密文外壳：只带分组、纪元、序号与密文。

use alloc::vec::Vec;

use crate::{
    error::{CryptoError, Result},
    session::group::id::GroupId,
    wire::{Reader, Writer},
};

/// 随机数宽度。
pub const NONCE_LEN: usize = 24;

/// 一条群消息的密文外壳。
#[derive(Clone, PartialEq, Eq)]
pub struct SenderKeyMessage {
    group: GroupId,
    epoch: u32,
    index: u32,
    nonce: [u8; NONCE_LEN],
    ciphertext: Vec<u8>,
}

impl SenderKeyMessage {
    /// 由发送链组装一条消息（签名覆盖附加数据，这里只装字段）。
    pub(crate) fn new(
        group: GroupId,
        epoch: u32,
        index: u32,
        nonce: [u8; NONCE_LEN],
        ciphertext: Vec<u8>,
    ) -> Self {
        Self {
            group,
            epoch,
            index,
            nonce,
            ciphertext,
        }
    }

    /// 线格式。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(1);
        writer.raw(self.group.as_bytes());
        writer.u32(self.epoch);
        writer.u32(self.index);
        writer.raw(&self.nonce);
        writer.raw(&self.ciphertext);
        writer.finish()
    }

    /// 解析线格式。
    ///
    /// # Errors
    ///
    /// 版本未知或长度不足时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("message version")?;
        if version != 1 {
            return Err(CryptoError::UnknownVersion { version });
        }
        let group = GroupId::from_bytes(reader.array("group")?);
        let epoch = reader.u32("epoch")?;
        let index = reader.u32("index")?;
        let nonce = reader.array("nonce")?;
        let ciphertext = reader.remaining().to_vec();
        Ok(Self {
            group,
            epoch,
            index,
            nonce,
            ciphertext,
        })
    }

    /// 随机数。
    #[must_use]
    pub const fn nonce(&self) -> &[u8; NONCE_LEN] {
        &self.nonce
    }

    /// 密文。
    #[must_use]
    pub fn ciphertext(&self) -> &[u8] {
        &self.ciphertext
    }

    /// 所属分组。
    #[must_use]
    pub const fn group(&self) -> GroupId {
        self.group
    }

    /// 纪元号。
    #[must_use]
    pub const fn epoch(&self) -> u32 {
        self.epoch
    }

    /// 序号。
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }
}

impl core::fmt::Debug for SenderKeyMessage {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SenderKeyMessage")
            .field("epoch", &self.epoch)
            .field("index", &self.index)
            .field("ciphertext_len", &self.ciphertext.len())
            .finish_non_exhaustive()
    }
}

/// AEAD 附加数据：分组、纪元与序号，保证消息不能被挪到别的位置复用。
pub(crate) fn associated(group: GroupId, epoch: u32, index: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(40);
    out.extend_from_slice(group.as_bytes());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&index.to_be_bytes());
    out
}
