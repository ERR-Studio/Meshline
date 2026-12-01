// SPDX-License-Identifier: GPL-3.0-or-later
//! 版本自己的线格式：条目按 `peer_id` 排序、签名按公钥排序，因此同一份内容的字节只有一种。

use crate::DiscoveryError;
use crate::bootstrap::entry::BootstrapEntry;
use crate::bootstrap::publication::{BootstrapSignature, Publication};
use crate::bootstrap::wire::{Reader, Writer};

impl Publication {
    /// 线格式编码。
    ///
    /// # Errors
    ///
    /// 字段超长时返回错误。
    pub fn encode(&self) -> Result<Vec<u8>, DiscoveryError> {
        let mut writer = Writer::new();
        writer.u64(self.version).bytes(&self.prev_hash)?;
        writer.u64(self.issued_at);
        let count = u8::try_from(self.entries.len()).map_err(|_| DiscoveryError::Malformed {
            reason: "more than 255 bootstrap entries",
        })?;
        writer.u8(count);
        for entry in &self.entries {
            entry.encode(&mut writer)?;
        }
        let signatures =
            u8::try_from(self.signatures.len()).map_err(|_| DiscoveryError::Malformed {
                reason: "more than 255 signatures",
            })?;
        writer.u8(signatures);
        for signature in &self.signatures {
            writer
                .bytes(&signature.signer)?
                .bytes(&signature.signature)?;
        }
        Ok(writer.finish())
    }

    /// 线格式解码。只保证结构与规范顺序，不校验任何签名。
    ///
    /// # Errors
    ///
    /// 字节不足、条目未排序或含重复时返回错误。
    pub fn decode(bytes: &[u8]) -> Result<Self, DiscoveryError> {
        let mut reader = Reader::new(bytes);
        let version = reader.u64()?;
        let prev_hash = crate::bootstrap::entry::array32(&mut reader)?;
        let issued_at = reader.u64()?;
        let count = usize::from(reader.u8()?);
        if count == 0 {
            return Err(DiscoveryError::Malformed {
                reason: "a bootstrap version with no entries is not a list",
            });
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            entries.push(BootstrapEntry::decode(&mut reader)?);
        }
        if entries
            .windows(2)
            .any(|pair| pair[0].peer_id() >= pair[1].peer_id())
        {
            return Err(DiscoveryError::Malformed {
                reason: "bootstrap entries are not in canonical peer order",
            });
        }
        let signature_count = usize::from(reader.u8()?);
        let mut signatures = Vec::with_capacity(signature_count);
        for _ in 0..signature_count {
            let signer = crate::bootstrap::entry::array32(&mut reader)?;
            let signature: [u8; 64] =
                reader
                    .bytes()?
                    .try_into()
                    .map_err(|_| DiscoveryError::Malformed {
                        reason: "signature field is not 64 bytes",
                    })?;
            signatures.push(BootstrapSignature { signer, signature });
        }
        reader.finish()?;
        Ok(Self {
            version,
            prev_hash,
            entries,
            issued_at,
            signatures,
        })
    }
}
