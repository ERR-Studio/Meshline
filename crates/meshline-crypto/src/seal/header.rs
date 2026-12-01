// SPDX-License-Identifier: GPL-3.0-or-later
//! 外层头：转发节点能看见的那一层，字段顺序与长度都写死。

use alloc::vec::Vec;

use crate::{
    error::{CryptoError, Result},
    seal::{WRAP_NONCE_LEN, WRAPPED_KEY_LEN},
    wire::{Reader, Writer},
};

/// 外层头长度（字节）：版本 + 档位 + 标签 + 时间桶 + 包裹随机数 + 包裹密钥。
pub const HEADER_LEN: usize = 1 + 1 + 8 + 4 + WRAP_NONCE_LEN + WRAPPED_KEY_LEN;

/// 外层头。字段顺序固定，长度写死，便于逐字节比对。
pub(crate) struct Header {
    pub(crate) bucket_class: u8,
    pub(crate) tag: [u8; 8],
    pub(crate) timestamp_bucket: u32,
    pub(crate) wrap_nonce: [u8; super::WRAP_NONCE_LEN],
    pub(crate) wrapped_key: Vec<u8>,
}

impl Header {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(super::SEAL_VERSION);
        writer.u8(self.bucket_class);
        writer.raw(&self.tag);
        writer.u32(self.timestamp_bucket);
        writer.raw(&self.wrap_nonce);
        writer.raw(&self.wrapped_key);
        writer.finish()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<(Self, usize)> {
        let mut reader = Reader::new(bytes);
        let version = reader.u8("seal version")?;
        if version != super::SEAL_VERSION {
            return Err(CryptoError::UnknownVersion { version });
        }
        let bucket_class = reader.u8("bucket class")?;
        let tag = reader.array("recipient tag")?;
        let timestamp_bucket = reader.u32("timestamp bucket")?;
        let wrap_nonce = reader.array("wrap nonce")?;
        let wrapped_key = reader
            .bytes(super::WRAPPED_KEY_LEN, "wrapped key")?
            .to_vec();
        Ok((
            Self {
                bucket_class,
                tag,
                timestamp_bucket,
                wrap_nonce,
                wrapped_key,
            },
            HEADER_LEN,
        ))
    }

    pub(crate) fn associated(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(14);
        out.push(super::SEAL_VERSION);
        out.push(self.bucket_class);
        out.extend_from_slice(&self.tag);
        out.extend_from_slice(&self.timestamp_bucket.to_be_bytes());
        out
    }
}
