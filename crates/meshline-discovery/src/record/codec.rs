// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录的线格式：版本、类型、键、签发时间、有效期、签发者、签名、负载。
//!
//! 负载用长度前缀包起来，所以一条记录的签名覆盖的字节与它在线上占的字节是同一个函数算出来的
//! ——读取侧重新编码一遍就能复算摘要，不存在第二种解释。

use crate::DiscoveryError;
use crate::key::{RecordKey, RecordKind};
use crate::record::payload::Payload;
use crate::record::wire;
use crate::record::{RECORD_VERSION, Record};

impl Record {
    /// 线格式字节。
    ///
    /// # Errors
    ///
    /// 负载编码失败时返回错误。
    pub fn encode(&self) -> Result<Vec<u8>, DiscoveryError> {
        let body = self.payload.encode()?;
        let mut writer = wire::Writer::new();
        writer
            .u8(RECORD_VERSION)
            .u8(self.kind.code())
            .bytes(self.key.as_bytes())?
            .u64(self.issued_at)
            .u32(self.ttl)
            .bytes(&self.signer)?
            .bytes(&self.signature)?
            .blob(&body)?;
        Ok(writer.finish())
    }

    /// 由线格式字节还原。还原只保证结构合法，**不保证签名有效**——那是 [`Record::verify`]。
    ///
    /// # Errors
    ///
    /// 版本不认识、字段越界或负载无法解码时返回错误。
    pub fn decode(bytes: &[u8]) -> Result<Self, DiscoveryError> {
        let mut reader = wire::Reader::new(bytes);
        if reader.u8()? != RECORD_VERSION {
            return Err(DiscoveryError::Malformed {
                reason: "unknown record wire version",
            });
        }
        let kind = RecordKind::from_code(reader.u8()?)?;
        let key = RecordKey::from_bytes(fixed(&mut reader)?);
        let issued_at = reader.u64()?;
        let ttl = reader.u32()?;
        let signer = fixed(&mut reader)?;
        let signature = fixed64(&mut reader)?;
        let body = reader.blob()?;
        reader.finish()?;
        let payload = Payload::decode(kind, body)?;
        Ok(Self {
            kind,
            key,
            issued_at,
            ttl,
            signer,
            payload,
            signature,
        })
    }
}

fn fixed(reader: &mut wire::Reader<'_>) -> Result<[u8; 32], DiscoveryError> {
    let bytes = reader.bytes()?;
    bytes.try_into().map_err(|_| DiscoveryError::Malformed {
        reason: "fixed-width field is not 32 bytes",
    })
}

fn fixed64(reader: &mut wire::Reader<'_>) -> Result<[u8; 64], DiscoveryError> {
    let bytes = reader.bytes()?;
    bytes.try_into().map_err(|_| DiscoveryError::Malformed {
        reason: "signature field is not 64 bytes",
    })
}
