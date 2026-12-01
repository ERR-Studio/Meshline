// SPDX-License-Identifier: GPL-3.0-or-later
//! 签发权：创世密钥环、门槛、以及一份版本被拒绝的各种理由。
//!
//! 门槛是常量而不是配置：放宽它等于改 ADR-0012。

use std::collections::BTreeSet;

use crate::DiscoveryError;

/// 创世密钥环的钥匙数目。
pub const GENESIS_KEY_COUNT: usize = 7;

/// 常规接受门槛：4-of-7。
pub const GENESIS_THRESHOLD: usize = 4;

/// 升级门槛：6-of-7。
pub const ESCALATED_THRESHOLD: usize = 6;

/// 运营者门槛：3 个不同运营者。
pub const OPERATOR_THRESHOLD: usize = 3;

/// 对称差预算的分母：`drift(anchor) ≤ 1/3`。
pub const DRIFT_DENOMINATOR: usize = 3;

/// 创世密钥环：七把分持在不同运营者手上的公钥。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GenesisKeyring {
    keys: Vec<[u8; 32]>,
}

impl GenesisKeyring {
    /// 由七把公钥构造。
    ///
    /// 钥匙怎么分持是组织安排（ADR-0012「待拍板」），因此这里不写死任何一把，由装配层注入。
    ///
    /// # Errors
    ///
    /// 张数不是 7 或存在重复时返回 [`Rejection::Keyring`]。
    pub fn new(keys: Vec<[u8; 32]>) -> Result<Self, Rejection> {
        if keys.len() != GENESIS_KEY_COUNT {
            return Err(Rejection::Keyring(
                "the genesis keyring must hold exactly seven keys",
            ));
        }
        let unique: BTreeSet<_> = keys.iter().copied().collect();
        if unique.len() != keys.len() {
            return Err(Rejection::Keyring("the genesis keyring repeats a key"));
        }
        Ok(Self { keys })
    }

    /// 钥匙集合。
    #[must_use]
    pub fn keys(&self) -> &[[u8; 32]] {
        &self.keys
    }
}

/// 一份版本被拒绝的原因。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Rejection {
    /// 版本号没有前进。
    #[error("version {offered} does not advance on the known version {known}")]
    Stale {
        /// 本端已知的最高版本。
        known: u64,
        /// 收到的版本号。
        offered: u64,
    },
    /// `prev_hash` 指向一个本端不知道的版本。
    #[error(
        "prev_hash points at no known version: the publication skips a step this node can verify"
    )]
    UnknownPredecessor,
    /// 密钥环本身不合法。
    #[error("genesis keyring is invalid: {0}")]
    Keyring(&'static str),
    /// 与 anchor 的对称差超过预算。
    #[error("drift of {drift} entries against an anchor of {anchor} exceeds the one-third budget")]
    OverBudget {
        /// 对称差条目数。
        drift: usize,
        /// anchor 的条目数。
        anchor: usize,
    },
    /// 签名数量不足。
    #[error(
        "only {genesis} genesis and {operators} operator signatures; this change needs the escalated threshold"
    )]
    UnderSigned {
        /// 有效的创世签名数。
        genesis: usize,
        /// 有效的运营者签名数。
        operators: usize,
    },
    /// 版本内容本身不合规范。
    #[error("bootstrap version is malformed: {0}")]
    Malformed(Box<DiscoveryError>),
}

impl From<DiscoveryError> for Rejection {
    fn from(error: DiscoveryError) -> Self {
        Self::Malformed(Box::new(error))
    }
}

/// 一次 `offer` 的结果。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// 新版本被接受。
    Accepted {
        /// 这次接受是否把 `anchor` 前移到了新版本。
        anchor_advanced: bool,
    },
    /// 版本已经存在或没有胜出，链不变。
    Ignored {
        /// 为什么没有替换：同版本同内容，或同版本但签名更少。
        reason: &'static str,
    },
}
