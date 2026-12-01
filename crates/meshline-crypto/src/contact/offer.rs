// SPDX-License-Identifier: GPL-3.0-or-later
//! 联系人邀请：一次线下交换要带走的东西。
//!
//! 邀请含身份公钥、该身份的若干设备描述、显示名与随机数。它不带签名——它本身就是当面或
//! 扫码给出的，真实性来自交换渠道；二维码串自带版本与校验和，短码与确认摘要则压住「抄错」
//! 和「被换成另一个邀请」这两种情况。
//!
//! 设备描述只有 96 字节，ML-KEM 封装公钥（1184 字节）不进二维码，只在会话预共享包里出现，
//! 并由描述里的摘要钉住（[`crate::device::DevicePublicKeys::new`]）。

use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{
    b32,
    device::descriptor::DeviceDescriptor,
    error::{CryptoError, Result},
    hash::{self, Hash},
    identity::IdentityPublic,
    wire::{Reader, Writer},
};

/// 一条邀请里最多容纳的设备数。
pub const MAX_DEVICES: usize = 8;

/// 显示名的字节上限。
pub const MAX_NAME: usize = 48;

/// 邀请的线格式版本。
pub const OFFER_VERSION: u8 = 1;

/// 二维码文本的固定前缀。
const TEXT_PREFIX: &str = "MHC1";

/// 校验和宽度。
const CHECKSUM_LEN: usize = 2;

/// 一份联系人邀请。
#[derive(Clone, PartialEq, Eq)]
pub struct ContactOffer {
    identity: IdentityPublic,
    display_name: String,
    devices: Vec<DeviceDescriptor>,
    nonce: [u8; Self::NONCE_LEN],
}

impl ContactOffer {
    /// 随机数宽度。
    pub const NONCE_LEN: usize = 16;

    /// 组装一份邀请。
    ///
    /// # Errors
    ///
    /// 设备数超过 [`MAX_DEVICES`] 返回 [`CryptoError::TooManyDevices`]；显示名超过
    /// [`MAX_NAME`] 返回 [`CryptoError::TextTooLong`]。
    pub fn new(
        identity: IdentityPublic,
        display_name: &str,
        devices: Vec<DeviceDescriptor>,
        nonce: [u8; Self::NONCE_LEN],
    ) -> Result<Self> {
        if devices.len() > MAX_DEVICES {
            return Err(CryptoError::TooManyDevices { max: MAX_DEVICES });
        }
        if display_name.len() > MAX_NAME {
            return Err(CryptoError::TextTooLong {
                field: "display name",
                max: MAX_NAME,
            });
        }
        Ok(Self {
            identity,
            display_name: display_name.to_owned(),
            devices,
            nonce,
        })
    }

    /// 规范编码（不含校验和）。
    ///
    /// 长度都由 [`Self::new`] 约束过（显示名 ≤ 48 字节、设备 ≤ 8 台），因此这里不会失败。
    fn payload(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(OFFER_VERSION);
        writer.raw(&self.identity.to_bytes());
        writer.u8(self.display_name.len() as u8);
        writer.raw(self.display_name.as_bytes());
        writer.u8(self.devices.len() as u8);
        for device in &self.devices {
            writer.raw(device.signing_bytes());
            writer.raw(device.agreement_bytes());
            writer.raw(device.kem_digest_bytes());
        }
        writer.raw(&self.nonce);
        writer.finish()
    }

    /// 规范编码 + 校验和，短码与确认摘要都从这段字节算出。
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let payload = self.payload();
        let mut bytes = payload.clone();
        bytes.extend_from_slice(&checksum(&payload));
        bytes
    }

    /// 解析规范编码。
    ///
    /// # Errors
    ///
    /// 版本未知、长度不符、校验和不符、设备数超限或尾部多余字节时返回错误。
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < CHECKSUM_LEN + 1 {
            return Err(CryptoError::malformed("contact offer is too short"));
        }
        let split = bytes.len() - CHECKSUM_LEN;
        let (payload, trailer) = bytes.split_at(split);
        if !hash::ct_eq(&checksum(payload), trailer) {
            return Err(CryptoError::BadChecksum);
        }
        let mut reader = Reader::new(payload);
        let version = reader.u8("offer version")?;
        if version != OFFER_VERSION {
            return Err(CryptoError::UnknownVersion { version });
        }
        let identity = IdentityPublic::from_bytes(reader.array("identity key")?)?;
        let name_len = usize::from(reader.u8("display name length")?);
        if name_len > MAX_NAME {
            return Err(CryptoError::TextTooLong {
                field: "display name",
                max: MAX_NAME,
            });
        }
        let name_bytes = reader.bytes(name_len, "display name")?;
        let display_name = core::str::from_utf8(name_bytes)
            .map_err(|_| CryptoError::malformed("display name is not valid utf-8"))?
            .to_owned();
        let count = usize::from(reader.u8("device count")?);
        if count > MAX_DEVICES {
            return Err(CryptoError::TooManyDevices { max: MAX_DEVICES });
        }
        let mut devices = Vec::with_capacity(count);
        for _ in 0..count {
            let signing = reader.array("device signing key")?;
            let agreement = reader.array("device agreement key")?;
            let kem = reader.array("device kem digest")?;
            devices.push(DeviceDescriptor::from_bytes(signing, agreement, kem));
        }
        let nonce = reader.array("nonce")?;
        reader.finish()?;
        Ok(Self {
            identity,
            display_name,
            devices,
            nonce,
        })
    }

    /// 渲染成一段二维码文本：`MHC1-XXXXX-…`。
    #[must_use]
    pub fn to_compact_string(&self) -> String {
        let encoded = b32::encode(&self.to_bytes());
        let mut out = String::with_capacity(encoded.len() + encoded.len() / 5 + 5);
        out.push_str(TEXT_PREFIX);
        for (index, ch) in encoded.chars().enumerate() {
            if index % 5 == 0 {
                out.push('-');
            }
            out.push(ch);
        }
        out
    }

    /// 解析二维码文本；大小写与分隔符不影响结果。
    ///
    /// # Errors
    ///
    /// 前缀不符、含字母表外字符或内部结构不合法时返回错误。
    pub fn from_compact_string(text: &str) -> Result<Self> {
        let stripped: String = text
            .chars()
            .filter(|ch| *ch != '-' && !ch.is_whitespace())
            .collect::<String>()
            .to_ascii_uppercase();
        let body = stripped
            .strip_prefix(TEXT_PREFIX)
            .ok_or(CryptoError::InvalidIdentityText)?;
        let bytes = b32::decode_variable(body)?;
        Self::from_bytes(&bytes)
    }

    /// 邀请内容的摘要，用于短码、确认摘要与去重。
    #[must_use]
    pub fn digest(&self) -> Hash {
        hash::digest("meshline.contact.offer.v1", &[&self.to_bytes()])
    }

    /// 邀请自带的身份公钥。
    #[must_use]
    pub const fn identity(&self) -> &IdentityPublic {
        &self.identity
    }

    /// 邀请自带的设备描述。
    #[must_use]
    pub fn devices(&self) -> &[DeviceDescriptor] {
        &self.devices
    }

    /// 显示名。
    #[must_use]
    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    /// 随机数。
    #[must_use]
    pub const fn nonce(&self) -> &[u8; Self::NONCE_LEN] {
        &self.nonce
    }
}

fn checksum(payload: &[u8]) -> [u8; CHECKSUM_LEN] {
    let full = hash::digest("meshline.contact.offer.check.v1", &[payload]);
    let mut out = [0u8; CHECKSUM_LEN];
    out.copy_from_slice(&full.as_bytes()[..CHECKSUM_LEN]);
    out
}

impl core::fmt::Debug for ContactOffer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ContactOffer")
            .field("identity", &self.identity.id())
            .field("display_name", &self.display_name)
            .field("devices", &self.devices.len())
            .finish_non_exhaustive()
    }
}
