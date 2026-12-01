// SPDX-License-Identifier: GPL-3.0-or-later
//! 一份 bootstrap 版本（ADR-0012 第 3 节）。
//!
//! ```text
//! Publication = { version, prev_hash, entries[], issued_at, signatures[] }
//! ```
//!
//! 版本自签名且可被任何人转发：签名覆盖的是**去掉签名之后的整份内容**的摘要，所以拿到一份版本
//! 的人可以在不认识签发者的情况下先看内容、再逐把钥匙校验签名。`prev_hash` 指向上一版本的摘要，
//! 因此版本构成一条链，分叉无处可藏。

use crate::DiscoveryError;
mod codec;

use crate::bootstrap::entry::BootstrapEntry;
use crate::bootstrap::wire::Writer;
use crate::digest::digest;
use crate::sign::{self, Key};

/// 版本签名覆盖的域分隔标签。
const VERSION_LABEL: &str = "meshline/bootstrap/version.v1";

/// 一个签名。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BootstrapSignature {
    /// 签名者的 Ed25519 公钥。
    pub signer: [u8; 32],
    /// 签名本身。
    pub signature: [u8; 64],
}

/// 一份可转发的 bootstrap 版本。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Publication {
    version: u64,
    prev_hash: [u8; 32],
    entries: Vec<BootstrapEntry>,
    issued_at: u64,
    signatures: Vec<BootstrapSignature>,
}

impl Publication {
    /// 建一份版本，并按规范顺序排列条目。
    ///
    /// 条目按 `peer_id` 排序后再签名：否则同一份列表的两种排列会算出两个摘要，攻击者可以借此
    /// 在"同版本"上做出无穷多份互不相容的副本。
    ///
    /// # Errors
    ///
    /// 条目重复、为空，或条目编码失败时返回错误。
    pub fn new(
        version: u64,
        prev_hash: [u8; 32],
        mut entries: Vec<BootstrapEntry>,
        issued_at: u64,
    ) -> Result<Self, DiscoveryError> {
        if entries.is_empty() {
            return Err(DiscoveryError::Malformed {
                reason: "a bootstrap version with no entries is not a list",
            });
        }
        entries.sort_by_key(|entry| *entry.peer_id());
        if entries
            .windows(2)
            .any(|pair| pair[0].peer_id() == pair[1].peer_id())
        {
            return Err(DiscoveryError::Malformed {
                reason: "the same peer appears twice in one version",
            });
        }
        Ok(Self {
            version,
            prev_hash,
            entries,
            issued_at,
            signatures: Vec::new(),
        })
    }

    /// 用给定的钥匙逐把签名（签名不重复、按公钥排序）。
    ///
    /// # Errors
    ///
    /// 内容编码失败时返回错误。
    pub fn seal(mut self, signers: &[&Key]) -> Result<Self, DiscoveryError> {
        let covered = self.digest()?;
        let mut signatures: Vec<BootstrapSignature> = signers
            .iter()
            .map(|key| BootstrapSignature {
                signer: key.public(),
                signature: key.sign(&covered),
            })
            .collect();
        signatures.sort_by_key(|signature| signature.signer);
        signatures.dedup_by_key(|signature| signature.signer);
        self.signatures = signatures;
        Ok(self)
    }

    /// 版本号。
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// 上一版本的摘要。
    #[must_use]
    pub const fn prev_hash(&self) -> &[u8; 32] {
        &self.prev_hash
    }

    /// 签发时间。
    #[must_use]
    pub const fn issued_at(&self) -> u64 {
        self.issued_at
    }

    /// 条目。
    #[must_use]
    pub fn entries(&self) -> &[BootstrapEntry] {
        &self.entries
    }

    /// 签名。
    #[must_use]
    pub fn signatures(&self) -> &[BootstrapSignature] {
        &self.signatures
    }

    /// 这份版本的摘要（也是下一版本 `prev_hash` 该填的值）。
    ///
    /// # Errors
    ///
    /// 条目编码失败时返回错误。
    pub fn digest(&self) -> Result<[u8; 32], DiscoveryError> {
        let mut writer = Writer::new();
        writer.u64(self.version).bytes(&self.prev_hash)?;
        let count = u8::try_from(self.entries.len()).map_err(|_| DiscoveryError::Malformed {
            reason: "more than 255 bootstrap entries",
        })?;
        writer.u8(count);
        for entry in &self.entries {
            entry.encode(&mut writer)?;
        }
        writer.u64(self.issued_at);
        Ok(digest(VERSION_LABEL, &[&writer.finish()]))
    }

    /// 参与签名的那些公钥的集合。
    #[must_use]
    pub fn signers(&self) -> Vec<[u8; 32]> {
        self.signatures
            .iter()
            .map(|signature| signature.signer)
            .collect()
    }

    /// 用给定的公钥集合数一数：有多少个签名真正通过校验。
    ///
    /// 只统计**去重之后**的签名者：同一把钥匙签两次不算两个人。
    ///
    /// # Errors
    ///
    /// 内容编码失败时返回错误。
    pub fn valid_signers(&self, candidates: &[[u8; 32]]) -> Result<Vec<[u8; 32]>, DiscoveryError> {
        let covered = self.digest()?;
        let mut accepted: Vec<[u8; 32]> = Vec::new();
        for signature in &self.signatures {
            if !candidates.contains(&signature.signer) || accepted.contains(&signature.signer) {
                continue;
            }
            if sign::verify(&signature.signer, &covered, &signature.signature) {
                accepted.push(signature.signer);
            }
        }
        Ok(accepted)
    }
}
