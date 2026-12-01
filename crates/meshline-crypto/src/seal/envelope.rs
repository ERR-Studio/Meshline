//! 信封结构：外层头（可被转发节点看见）与内层主体（只有收件人可解）。
//!
//! 外层头只含：版本、长度档位、收件人标签、一次性封装、包裹好的内容密钥、粗化时间桶。
//! 发送方身份、收件人身份、精确时间与正文全部在内层，用一次性内容密钥加密。

use alloc::vec::Vec;

use meshline_core::{DeviceId, IdentityId};

use crate::{
    agreement::AgreementCiphertext,
    error::CryptoError,
    error::Result,
    hash,
    seal::bucket,
    wire::{Reader, Writer},
};

/// 进入转发路径前必须被隐藏的信封字段。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EnvelopeFields {
    /// 发送方身份。
    pub sender: IdentityId,
    /// 接收方身份；群组与 Channel 场景下是会话标识对应的收件设备身份。
    pub recipient: IdentityId,
    /// 发送方本地时钟，毫秒。规格 C-SEC-2 禁止它明文出现在转发路径上。
    pub sent_at_ms: u64,
}

/// 外层头长度（字节）：版本 + 档位 + 标签 + 封装 + 包裹密钥 + 时间桶。
pub const HEADER_LEN: usize = 1
    + 1
    + 8
    + super::AGREEMENT_CIPHERTEXT_LEN
    + super::WRAP_NONCE_LEN
    + super::WRAPPED_KEY_LEN
    + 4;

/// 解密后的完整信封。
pub struct SealedEnvelope {
    fields: EnvelopeFields,
    device: DeviceId,
    payload: Vec<u8>,
    signature: [u8; 64],
}

impl SealedEnvelope {
    /// 组装（由 `open` 内部使用）。
    pub(crate) fn new(
        fields: EnvelopeFields,
        device: DeviceId,
        payload: Vec<u8>,
        signature: [u8; 64],
    ) -> Self {
        Self {
            fields,
            device,
            payload,
            signature,
        }
    }

    /// 信封字段。
    #[must_use]
    pub const fn fields(&self) -> &EnvelopeFields {
        &self.fields
    }

    /// 正文。
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// 发送方设备标识。
    #[must_use]
    pub const fn sender_device(&self) -> DeviceId {
        self.device
    }

    /// 用联系人里该设备的描述校验内层签名；签名覆盖身份、设备、收件设备、时间与正文。
    ///
    /// # Errors
    ///
    /// 签名不符或设备不符时返回 [`CryptoError::InvalidSignature`]。
    pub fn authenticate(&self, sender: &crate::device::DeviceDescriptor) -> Result<()> {
        if sender.id() != self.device {
            return Err(CryptoError::IdentityMismatch {
                what: "envelope signer is not the expected device",
            });
        }
        sender.verify(&self.signing_payload(), &self.signature)
    }

    fn signing_payload(&self) -> Vec<u8> {
        inner_signing_input(
            self.fields.sender,
            self.device,
            self.fields.recipient,
            self.fields.sent_at_ms,
            &self.payload,
        )
    }
}

impl core::fmt::Debug for SealedEnvelope {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SealedEnvelope")
            .field("recipient", &self.fields.recipient)
            .field("payload_len", &self.payload.len())
            .finish_non_exhaustive()
    }
}

pub(crate) fn inner_signing_input(
    sender: IdentityId,
    device: DeviceId,
    recipient: IdentityId,
    sent_at_ms: u64,
    payload: &[u8],
) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.raw(sender.as_bytes());
    writer.raw(device.as_bytes());
    writer.raw(recipient.as_bytes());
    writer.u64(sent_at_ms);
    writer.raw(payload);
    hash::joined(&[b"meshline.seal.inner.v1", &writer.finish()])
}

/// 外层头。字段顺序固定，长度写死，便于逐字节比对。
pub(crate) struct Header {
    pub(crate) bucket_class: u8,
    pub(crate) tag: [u8; 8],
    pub(crate) agreement: AgreementCiphertext,
    pub(crate) wrap_nonce: [u8; super::WRAP_NONCE_LEN],
    pub(crate) wrapped_key: Vec<u8>,
    pub(crate) timestamp_bucket: u32,
}

impl Header {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.u8(super::SEAL_VERSION);
        writer.u8(self.bucket_class);
        writer.raw(&self.tag);
        writer.raw(&self.agreement.to_bytes());
        writer.raw(&self.wrap_nonce);
        writer.raw(&self.wrapped_key);
        writer.u32(self.timestamp_bucket);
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
        let agreement = AgreementCiphertext::from_bytes(
            reader.bytes(super::AGREEMENT_CIPHERTEXT_LEN, "agreement")?,
        )?;
        let wrap_nonce = reader.array("wrap nonce")?;
        let wrapped_key = reader
            .bytes(super::WRAPPED_KEY_LEN, "wrapped key")?
            .to_vec();
        let timestamp_bucket = reader.u32("timestamp bucket")?;
        Ok((
            Self {
                bucket_class,
                tag,
                agreement,
                wrap_nonce,
                wrapped_key,
                timestamp_bucket,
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

/// 内层明文：身份、设备、精确时间、正文。
pub(crate) fn encode_inner(
    sender: IdentityId,
    device: DeviceId,
    sent_at_ms: u64,
    payload: &[u8],
    signature: &[u8; 64],
) -> Result<Vec<u8>> {
    let mut writer = Writer::new();
    writer.raw(sender.as_bytes());
    writer.raw(device.as_bytes());
    writer.u64(sent_at_ms);
    writer.field(payload)?;
    writer.raw(signature);
    Ok(writer.finish())
}

pub(crate) fn decode_inner(
    plaintext: &[u8],
    recipient: IdentityId,
) -> Result<(EnvelopeFields, DeviceId, Vec<u8>, [u8; 64])> {
    let mut reader = Reader::new(plaintext);
    let sender = IdentityId::from_bytes(reader.array("sender")?);
    let device = DeviceId::from_bytes(reader.array("sender device")?);
    let sent_at_ms = reader.u64("sent at")?;
    let payload = reader.field("payload")?.to_vec();
    let signature = reader.array("inner signature")?;
    if reader.remaining().iter().any(|byte| *byte != 0) {
        return Err(CryptoError::malformed("inner padding is not zero"));
    }
    Ok((
        EnvelopeFields {
            sender,
            recipient,
            sent_at_ms,
        },
        device,
        payload,
        signature,
    ))
}

/// 计算某个档位下正文能用的最大长度。
#[must_use]
pub fn payload_capacity(bucket_class: usize) -> Option<usize> {
    let total = bucket::bucket_size(bucket_class)?;
    // AEAD 标签 16 + 发送方 32 + 设备 32 + 精确时间 8 + 正文长度前缀 2 + 内层签名 64。
    let overhead = HEADER_LEN + 16 + 32 + 32 + 8 + 2 + 64;
    Some(total.saturating_sub(overhead))
}
