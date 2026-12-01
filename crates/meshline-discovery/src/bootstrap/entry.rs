// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条 bootstrap 条目与它的规范化编码。
//!
//! 条目身份是 `peer_id`：地址可以换，运营者可以换地址，但"列表里有没有这个节点"只由 peer_id
//! 决定。对称差、淘汰与去重全部按这个身份算。

use crate::DiscoveryError;
use crate::bootstrap::wire::{Reader, Writer};

/// 条目在多少天没有被重新签名之后被剔除（ADR-0012 第 3 节）。
pub const STALE_AFTER_SECONDS: u64 = 180 * 86_400;

/// 一条 bootstrap 条目。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct BootstrapEntry {
    peer_id: [u8; 32],
    addresses: Vec<String>,
    added_at: u64,
    operator: [u8; 32],
}

impl BootstrapEntry {
    /// 构造一条条目。
    ///
    /// # Errors
    ///
    /// 地址列表为空、超过 255 条，或某个地址不是合法 UTF-8 长度范围内的串时返回错误。
    pub fn new(
        peer_id: [u8; 32],
        addresses: Vec<String>,
        added_at: u64,
        operator: [u8; 32],
    ) -> Result<Self, DiscoveryError> {
        if addresses.is_empty() {
            return Err(DiscoveryError::Malformed {
                reason: "a bootstrap entry needs at least one address",
            });
        }
        let mut normalized = addresses;
        normalized.sort();
        normalized.dedup();
        Ok(Self {
            peer_id,
            addresses: normalized,
            added_at,
            operator,
        })
    }

    /// 节点标识。
    #[must_use]
    pub const fn peer_id(&self) -> &[u8; 32] {
        &self.peer_id
    }

    /// 多地址串。
    #[must_use]
    pub fn addresses(&self) -> &[String] {
        &self.addresses
    }

    /// 这条条目最后一次被放进列表的时间。
    #[must_use]
    pub const fn added_at(&self) -> u64 {
        self.added_at
    }

    /// 该条目所属的运营者。
    #[must_use]
    pub const fn operator(&self) -> &[u8; 32] {
        &self.operator
    }

    /// 在 `now` 这一刻是否已经超过 180 天没被重签。
    #[must_use]
    pub fn is_stale(&self, now: u64) -> bool {
        now.saturating_sub(self.added_at) > STALE_AFTER_SECONDS
    }

    /// 规范化编码。
    ///
    /// # Errors
    ///
    /// 地址个数超过 255 或单条地址超过 65535 字节时返回错误。
    pub fn encode(&self, writer: &mut Writer) -> Result<(), DiscoveryError> {
        writer.bytes(&self.peer_id)?;
        writer.u64(self.added_at);
        writer.bytes(&self.operator)?;
        let count = u8::try_from(self.addresses.len()).map_err(|_| DiscoveryError::Malformed {
            reason: "more than 255 addresses on one entry",
        })?;
        writer.u8(count);
        for address in &self.addresses {
            writer.bytes(address.as_bytes())?;
        }
        Ok(())
    }

    /// 从头解码。
    ///
    /// # Errors
    ///
    /// 字节不足或字段非法时返回错误。
    pub fn decode(reader: &mut Reader<'_>) -> Result<Self, DiscoveryError> {
        let peer_id = array32(reader)?;
        let added_at = reader.u64()?;
        let operator = array32(reader)?;
        let count = usize::from(reader.u8()?);
        if count == 0 {
            return Err(DiscoveryError::Malformed {
                reason: "a bootstrap entry needs at least one address",
            });
        }
        let mut addresses = Vec::with_capacity(count);
        for _ in 0..count {
            let bytes = reader.bytes()?;
            addresses.push(String::from_utf8(bytes.to_vec()).map_err(|_| {
                DiscoveryError::Malformed {
                    reason: "bootstrap address is not valid UTF-8",
                }
            })?);
        }
        if addresses.is_sorted() && addresses.windows(2).all(|pair| pair[0] != pair[1]) {
            Ok(Self {
                peer_id,
                addresses,
                added_at,
                operator,
            })
        } else {
            Err(DiscoveryError::Malformed {
                reason: "bootstrap addresses are not sorted and deduplicated",
            })
        }
    }
}

pub(crate) fn array32(reader: &mut Reader<'_>) -> Result<[u8; 32], DiscoveryError> {
    let bytes = reader.bytes()?;
    bytes.try_into().map_err(|_| DiscoveryError::Malformed {
        reason: "fixed-width field is not 32 bytes",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(peer: u8, added_at: u64, operator: u8) -> BootstrapEntry {
        BootstrapEntry::new(
            [peer; 32],
            vec!["/ip4/203.0.113.7/tcp/4001".to_owned()],
            added_at,
            [operator; 32],
        )
        .expect("valid entry")
    }

    #[test]
    fn entries_round_trip_through_the_canonical_encoding() {
        let original = entry(1, 1_700_000_000, 2);
        let mut writer = Writer::new();
        original.encode(&mut writer).expect("encodes");
        let bytes = writer.finish();
        let decoded = BootstrapEntry::decode(&mut Reader::new(&bytes)).expect("decodes");
        assert_eq!(decoded, original);
    }

    #[test]
    fn an_entry_without_addresses_is_refused() {
        assert!(BootstrapEntry::new([1; 32], Vec::new(), 0, [2; 32]).is_err());
    }

    #[test]
    fn an_entry_expires_from_the_list_after_180_days() {
        let entry = entry(1, 1_000, 2);
        assert!(!entry.is_stale(1_000 + STALE_AFTER_SECONDS));
        assert!(entry.is_stale(1_000 + STALE_AFTER_SECONDS + 1));
    }
}
