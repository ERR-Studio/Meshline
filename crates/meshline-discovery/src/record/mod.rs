// SPDX-License-Identifier: GPL-3.0-or-later
//! 自签名的 DHT 记录（ADR-0012 第 2 节：全部签名、全部带 TTL）。
//!
//! 一条记录在线上就是一段字节：类型、键、签发时间、有效期、签发者公钥、签名、负载。校验一条
//! 记录不需要任何外部目录，只需要两个输入——记录自己的字节和当前时间：
//!
//! 1. 签名覆盖 `H("meshline/record.v1" ‖ 类型 ‖ 键 ‖ 签发时间 ‖ 有效期 ‖ 负载)`，签发者公钥由
//!    记录携带；
//! 2. 键必须由负载与签发者算出来（[`Payload::expected_key`]），所以把记录搬到别的键下就不成立；
//! 3. 有效期不得超过该类型的上限，且必须还没过期。
//!
//! 想改任何一个字段都要重签；想换键就换个签发者或换个天序号，没有第三种办法。

mod codec;
pub mod payload;

pub(crate) mod wire;

use std::time::Duration;

use payload::transcript;
pub use payload::{ChannelInfo, Payload, PeerInfo, RelayInfo, StorageInfo};

use crate::DiscoveryError;
use crate::key::{RecordKey, RecordKind};
use crate::sign::{self, Key};

/// 线格式版本。
pub const RECORD_VERSION: u8 = 1;

/// 允许的时钟前偏（秒）。签发时间比本端时钟更晚超过这个幅度，记录就算无效。
///
/// 没有这条，一条 `issued_at` 写在一周之后的记录今天就能通过校验，而发布方还会拿到「还有一周 +
/// TTL」的有效期——等于让签发者自己决定记录能活多久。
pub const MAX_CLOCK_SKEW: u64 = 120;

/// 一条已签名的记录。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Record {
    kind: RecordKind,
    key: RecordKey,
    issued_at: u64,
    ttl: u32,
    signer: [u8; 32],
    payload: Payload,
    signature: [u8; 64],
}

impl Record {
    /// 用该类型的 TTL 上限签一条记录。
    ///
    /// 键由负载与签发者算出来，调用方不能随手指定一个别的键——这是自校验的前提。
    ///
    /// # Errors
    ///
    /// 负载编码失败时返回错误。
    pub fn seal(payload: Payload, issued_at: u64, key: &Key) -> Result<Self, DiscoveryError> {
        let ttl = payload.kind().max_ttl();
        Self::seal_with_ttl(payload, issued_at, key, ttl)
    }

    /// 用指定 TTL 签一条记录。
    ///
    /// # Errors
    ///
    /// TTL 超过该类型上限或为零、负载编码失败时返回错误。
    pub fn seal_with_ttl(
        payload: Payload,
        issued_at: u64,
        key: &Key,
        ttl: Duration,
    ) -> Result<Self, DiscoveryError> {
        let kind = payload.kind();
        let ttl = u32::try_from(ttl.as_secs()).map_err(|_| DiscoveryError::Expired {
            kind,
            reason: "ttl does not fit in 32 bits",
        })?;
        if ttl == 0 || ttl > u32::try_from(kind.max_ttl().as_secs()).unwrap_or(u32::MAX) {
            return Err(DiscoveryError::Expired {
                kind,
                reason: "ttl is zero or above the type's ceiling",
            });
        }
        let signer = key.public();
        let record_key = payload.expected_key(&signer);
        let body = payload.encode()?;
        let signature = key.sign(&transcript(kind, &record_key, issued_at, ttl, &body));
        Ok(Self {
            kind,
            key: record_key,
            issued_at,
            ttl,
            signer,
            payload,
            signature,
        })
    }

    /// 记录类型。
    #[must_use]
    pub const fn kind(&self) -> RecordKind {
        self.kind
    }

    /// 记录必须挂在的键。
    #[must_use]
    pub const fn key(&self) -> RecordKey {
        self.key
    }

    /// 签发者公钥。
    #[must_use]
    pub const fn signer(&self) -> &[u8; 32] {
        &self.signer
    }

    /// 负载。
    #[must_use]
    pub const fn payload(&self) -> &Payload {
        &self.payload
    }

    /// 过期时刻。
    #[must_use]
    pub const fn expires_at(&self) -> u64 {
        self.issued_at.saturating_add(self.ttl as u64)
    }

    /// 在 `now` 这一刻是否还有效。
    #[must_use]
    pub fn is_live(&self, now: u64) -> bool {
        now < self.expires_at()
    }

    /// 校验一条记录在 `now` 这一刻是否可信、是否还有效。
    ///
    /// # Errors
    ///
    /// 键与负载不匹配、TTL 超限、已过期或签名无效时返回错误。
    pub fn verify(&self, now: u64) -> Result<(), DiscoveryError> {
        if self.payload.kind() != self.kind {
            return Err(DiscoveryError::Malformed {
                reason: "payload does not match the record type",
            });
        }
        if self.payload.expected_key(&self.signer) != self.key {
            return Err(DiscoveryError::KeyMismatch { kind: self.kind });
        }
        let ceiling = u32::try_from(self.kind.max_ttl().as_secs()).unwrap_or(u32::MAX);
        if self.ttl == 0 || self.ttl > ceiling {
            return Err(DiscoveryError::Expired {
                kind: self.kind,
                reason: "ttl is zero or above the type's ceiling",
            });
        }
        if self.issued_at > now.saturating_add(MAX_CLOCK_SKEW) {
            return Err(DiscoveryError::Expired {
                kind: self.kind,
                reason: "the record is issued in the future",
            });
        }
        if !self.is_live(now) {
            return Err(DiscoveryError::Expired {
                kind: self.kind,
                reason: "the record has expired",
            });
        }
        let body = self.payload.encode()?;
        let covered = transcript(self.kind, &self.key, self.issued_at, self.ttl, &body);
        if !sign::verify(&self.signer, &covered, &self.signature) {
            return Err(DiscoveryError::Signature { what: "record" });
        }
        Ok(())
    }
}
