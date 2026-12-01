// SPDX-License-Identifier: GPL-3.0-or-later
//! 记录类型与键派生（ADR-0012 第 2、4 节）。
//!
//! 键一律是 `BLAKE3(key_type ‖ subject)` 的 32 字节结果，主题是节点标识、频道标识、内容根等。
//! 两类主题被**按天换桶**：[`DayBucket`] 进键，使同一频道的查询在不同日子之间不可关联
//! （ADR-0012 第 4 节：哈希一个稳定标识并不隐藏关联）。
//!
//! 键里不带任何通信关系字段：`peer`/`relay`/`storage` 只是可达性，`mailbox` 只是一个随机键。

mod day;
mod kind;

pub use day::{DAY_SECONDS, DayBucket};
pub use kind::RecordKind;

use crate::DiscoveryError;
use crate::digest::digest;

/// 一个 32 字节的 DHT 键。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct RecordKey([u8; 32]);

impl RecordKey {
    /// 由原始字节构造。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// 键字节。
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// `peer` 键：`H("meshline/peer" ‖ peer_id)`。
    #[must_use]
    pub fn peer(peer: &[u8; 32]) -> Self {
        Self(derive(RecordKind::Peer.label(), peer))
    }

    /// `relay` 键。
    #[must_use]
    pub fn relay(peer: &[u8; 32]) -> Self {
        Self(derive(RecordKind::Relay.label(), peer))
    }

    /// `storage` 键。
    #[must_use]
    pub fn storage(peer: &[u8; 32]) -> Self {
        Self(derive(RecordKind::Storage.label(), peer))
    }

    /// `manifest` 键。
    #[must_use]
    pub fn manifest(content_root: &[u8; 32]) -> Self {
        Self(derive(RecordKind::Manifest.label(), content_root))
    }

    /// `revocation` 键。
    #[must_use]
    pub fn revocation(identity: &[u8; 32]) -> Self {
        Self(derive(RecordKind::Revocation.label(), identity))
    }

    /// 唯一的 `bootstrap` 键。
    #[must_use]
    pub fn bootstrap() -> Self {
        Self(digest(RecordKind::Bootstrap.label(), &[]))
    }

    /// `channel` 键：`H("meshline/channel" ‖ channel_id ‖ day)`。
    #[must_use]
    pub fn channel(channel_id: &[u8; 32], day: DayBucket) -> Self {
        Self(digest(
            RecordKind::Channel.label(),
            &[channel_id, &day.to_bytes()],
        ))
    }

    /// `inbox` 键：`H("meshline/inbox" ‖ channel_id ‖ day)`。
    #[must_use]
    pub fn inbox(channel_id: &[u8; 32], day: DayBucket) -> Self {
        Self(digest(
            RecordKind::Inbox.label(),
            &[channel_id, &day.to_bytes()],
        ))
    }

    /// 一个随机的信箱键（每设备每小时一条真信箱 + 若干诱饵，ADR-0012 表格）。
    ///
    /// # Errors
    ///
    /// 操作系统随机源不可用时返回错误。
    pub fn mailbox() -> Result<Self, DiscoveryError> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes)
            .map_err(|_| DiscoveryError::Randomness("operating system randomness unavailable"))?;
        Ok(Self(bytes))
    }
}

fn derive(label: &str, subject: &[u8]) -> [u8; 32] {
    digest(label, &[subject])
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_nine_types_are_distinct_and_round_trip() {
        for kind in RecordKind::ALL {
            assert_eq!(RecordKind::from_code(kind.code()).expect("known"), kind);
        }
        let labels: std::collections::BTreeSet<_> =
            RecordKind::ALL.iter().map(|kind| kind.label()).collect();
        assert_eq!(labels.len(), 9, "no two types share a derivation domain");
        assert!(RecordKind::from_code(0).is_err());
        assert!(RecordKind::from_code(10).is_err());
    }

    #[test]
    fn ttls_match_the_adr_table() {
        assert_eq!(RecordKind::Peer.max_ttl(), Duration::from_secs(3600));
        assert_eq!(RecordKind::Relay.max_ttl(), Duration::from_secs(1800));
        assert_eq!(
            RecordKind::Inbox.max_ttl(),
            Duration::from_secs(8 * DAY_SECONDS)
        );
        assert_eq!(
            RecordKind::Manifest.max_ttl(),
            Duration::from_secs(30 * DAY_SECONDS)
        );
        assert_eq!(
            RecordKind::Bootstrap.max_ttl(),
            Duration::from_secs(DAY_SECONDS)
        );
    }

    #[test]
    fn a_channel_key_changes_with_the_day() {
        let channel = [7u8; 32];
        let today = DayBucket::from_index(100);
        let tomorrow = DayBucket::from_index(101);
        assert_ne!(
            RecordKey::channel(&channel, today),
            RecordKey::channel(&channel, tomorrow),
            "ADR-0012: the day bucket breaks linkage across days"
        );
        assert_eq!(
            RecordKey::channel(&channel, today),
            RecordKey::channel(&channel, today)
        );
        assert_ne!(
            RecordKey::channel(&channel, today),
            RecordKey::inbox(&channel, today),
            "channels and inboxes never share a key"
        );
    }

    #[test]
    fn mailbox_keys_are_unlinkable_random_values() {
        let first = RecordKey::mailbox().expect("randomness");
        let second = RecordKey::mailbox().expect("randomness");
        assert_ne!(first, second);
    }

    #[test]
    fn a_day_starts_at_midnight_utc() {
        assert_eq!(DayBucket::from_unix_seconds(0).index(), 0);
        assert_eq!(DayBucket::from_unix_seconds(DAY_SECONDS - 1).index(), 0);
        assert_eq!(DayBucket::from_unix_seconds(DAY_SECONDS).index(), 1);
    }
}
