// SPDX-License-Identifier: GPL-3.0-or-later
//! 版本链的接受规则（ADR-0012 第 3 节）。
//!
//! 一份新版本要被接受，必须**同时**满足四条：
//!
//! 1. **版本前进**：版本号高于本端已知的最高版本。
//! 2. **不跳过已知历史**：`prev_hash` 指向本端已知的某一版。跳到本端没有的版本一律拒收——这正是
//!    「跳过 anchor」的形状：分叉与跨版替换都没有落脚点。
//! 3. **预算之内**：与 `anchor` 的对称差不超过 `1/3`。基准钉在 `anchor` 上而不是上一版，小步会
//!    累积，六次「每次只换 1/3」之后早已越界。
//! 4. **签名够数**：`4-of-7` 创世密钥，或 `≥3` 个当前列表里的不同运营者。
//!
//! 唯一的例外是**升级门槛**：一份越预算的版本若同时带齐 `6-of-7` 创世签名与 `3` 个运营者签名，
//! 它被接受——而这恰好也是 `anchor` 前移的门槛。换一份崭新列表因此永远需要绝大多数人同意，
//! 而不是四把钥匙。

mod authority;
mod budget;

pub use authority::{
    DRIFT_DENOMINATOR, ESCALATED_THRESHOLD, GENESIS_KEY_COUNT, GENESIS_THRESHOLD, GenesisKeyring,
    OPERATOR_THRESHOLD, Rejection, Verdict,
};

use std::collections::BTreeMap;

use crate::bootstrap::entry::BootstrapEntry;
use crate::bootstrap::publication::Publication;

/// 一条版本链：本端已知的全部版本，加上当前的 `anchor`。
pub struct Chain {
    keyring: GenesisKeyring,
    anchor: Publication,
    versions: BTreeMap<u64, Publication>,
}

impl Chain {
    /// 以一个创世版本开局。
    ///
    /// 创世版本就是最初的 `anchor`，它必须带齐常规门槛的签名，且 `prev_hash` 全零。
    ///
    /// # Errors
    ///
    /// 创世版本签名不足、`prev_hash` 不为零或内容非法时返回拒绝原因。
    pub fn genesis(version: Publication, keyring: GenesisKeyring) -> Result<Self, Rejection> {
        if version.prev_hash() != &[0u8; 32] {
            return Err(Rejection::UnknownPredecessor);
        }
        let genesis = version.valid_signers(keyring.keys())?;
        if genesis.len() < GENESIS_THRESHOLD {
            return Err(Rejection::UnderSigned {
                genesis: genesis.len(),
                operators: 0,
            });
        }
        let mut versions = BTreeMap::new();
        versions.insert(version.version(), version.clone());
        Ok(Self {
            keyring,
            anchor: version,
            versions,
        })
    }

    /// 当前的 `anchor`。
    #[must_use]
    pub fn anchor(&self) -> &Publication {
        &self.anchor
    }

    /// 本端已知的最高版本。
    #[must_use]
    pub fn latest(&self) -> &Publication {
        // `versions` 永远非空：构造时就放进了创世版本，之后只增不减。
        self.versions
            .values()
            .next_back()
            .expect("the chain always holds at least its genesis version")
    }

    /// 还活着（180 天内被重签过）的条目。
    #[must_use]
    pub fn entries(&self, now: u64) -> Vec<&BootstrapEntry> {
        self.latest()
            .entries()
            .iter()
            .filter(|entry| !entry.is_stale(now))
            .collect()
    }

    /// 收到一份候选版本。
    ///
    /// # Errors
    ///
    /// 见 [`Rejection`]。
    pub fn offer(&mut self, candidate: Publication, _now: u64) -> Result<Verdict, Rejection> {
        let latest = self.latest().version();
        if candidate.version() < latest {
            return Err(Rejection::Stale {
                known: latest,
                offered: candidate.version(),
            });
        }
        // 每一条候选版本都要先过完整性检查，**包括与已知版本同号的那条**：同级替换同样能换掉整张
        // 列表，所以它不能走一条只数签名的捷径。
        if !self.chains_from_known(&candidate) {
            return Err(Rejection::UnknownPredecessor);
        }

        let (drift, anchor_len) = budget::drift(self.anchor(), &candidate);
        let genesis = candidate.valid_signers(self.keyring.keys())?.len();
        let operators = candidate
            .valid_signers(&budget::operators(self.latest()))?
            .len();
        let over_budget = drift * DRIFT_DENOMINATOR > anchor_len;
        let escalated = genesis >= ESCALATED_THRESHOLD && operators >= OPERATOR_THRESHOLD;

        if over_budget && !escalated {
            if genesis >= GENESIS_THRESHOLD || operators >= OPERATOR_THRESHOLD {
                return Err(Rejection::OverBudget {
                    drift,
                    anchor: anchor_len,
                });
            }
            return Err(Rejection::UnderSigned { genesis, operators });
        }
        if !over_budget && genesis < GENESIS_THRESHOLD && operators < OPERATOR_THRESHOLD {
            return Err(Rejection::UnderSigned { genesis, operators });
        }

        if candidate.version() == latest {
            return self.tie_break(candidate, genesis.max(operators));
        }

        let anchor_advanced = escalated;
        self.versions.insert(candidate.version(), candidate.clone());
        if anchor_advanced {
            self.anchor = candidate;
        }
        Ok(Verdict::Accepted { anchor_advanced })
    }

    /// `prev_hash` 是否指向本端已知的某一版。
    fn chains_from_known(&self, candidate: &Publication) -> bool {
        self.versions.values().any(|known| {
            known
                .digest()
                .map(|digest| &digest == candidate.prev_hash())
                .unwrap_or(false)
        })
    }

    /// 同号版本之间只比签名数——内容合法性已经在 [`Chain::offer`] 里判过了。
    fn tie_break(
        &mut self,
        candidate: Publication,
        new_signers: usize,
    ) -> Result<Verdict, Rejection> {
        if self
            .latest_digest()
            .is_some_and(|digest| candidate.digest().map(|own| own == digest).unwrap_or(false))
        {
            return Ok(Verdict::Ignored {
                reason: "this version is already known",
            });
        }
        let old_signers = self.latest().valid_signers(self.keyring.keys())?.len().max(
            self.latest()
                .valid_signers(&budget::operators(self.latest()))?
                .len(),
        );
        if new_signers > old_signers {
            self.versions.insert(candidate.version(), candidate);
            return Ok(Verdict::Accepted {
                anchor_advanced: false,
            });
        }
        Ok(Verdict::Ignored {
            reason: "an equal version carries at least as many signatures",
        })
    }

    fn latest_digest(&self) -> Option<[u8; 32]> {
        self.latest().digest().ok()
    }
}
