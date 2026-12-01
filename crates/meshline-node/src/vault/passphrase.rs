// SPDX-License-Identifier: GPL-3.0-or-later
//! 口令回退：Argon2id 派生设备密钥，终端提示不回显。
//!
//! 参数集随 `vault.toml` 落盘，所以日后调高成本不会让老密文打不开。默认取 OWASP 的 Argon2id
//! 下限（19 MiB、t=2、p=1）：手机与低配机器也撑得住，而每次解锁的代价已经足够让离线爆破昂贵。
//!
//! 口令本身从不写盘，也不进任何错误信息或日志。

use argon2::{Algorithm, Argon2, Params, Version};
use std::io::IsTerminal;

use super::error::VaultError;
use super::state_key::StateKey;

/// 盐宽度。
pub(super) const SALT_LEN: usize = 16;

/// 默认内存成本（KiB）。
pub(super) const DEFAULT_M_COST_KIB: u32 = 19_456;

/// 默认迭代次数。
pub(super) const DEFAULT_T_COST: u32 = 2;

/// 默认并行度。
pub(super) const DEFAULT_P_COST: u32 = 1;

/// 新口令的最短长度。Argon2 只让爆破变贵，不补弱口令。
pub(super) const MIN_CHARS: usize = 12;

/// 一份 `vault.toml` 里记下的派生参数。
pub(super) struct Kdf {
    /// 随机盐。
    pub(super) salt: [u8; SALT_LEN],
    /// 内存成本（KiB）。
    pub(super) m_cost_kib: u32,
    /// 迭代次数。
    pub(super) t_cost: u32,
    /// 并行度。
    pub(super) p_cost: u32,
}

impl Kdf {
    /// 一个新的参数集，盐来自操作系统随机源。
    pub(super) fn fresh() -> Result<Self, VaultError> {
        let mut salt = [0_u8; SALT_LEN];
        getrandom::fill(&mut salt).map_err(|_| VaultError::Random)?;
        Ok(Self {
            salt,
            m_cost_kib: DEFAULT_M_COST_KIB,
            t_cost: DEFAULT_T_COST,
            p_cost: DEFAULT_P_COST,
        })
    }
}

/// 由口令与参数派生设备密钥。
///
/// # Errors
///
/// 参数不合法（例如内存成本大到分配失败）时返回 [`VaultError::Malformed`]。
pub(super) fn derive(passphrase: &str, kdf: &Kdf) -> Result<StateKey, VaultError> {
    let params = Params::new(kdf.m_cost_kib, kdf.t_cost, kdf.p_cost, Some(StateKey::LEN)).map_err(
        |error| VaultError::Malformed {
            path: "the vault KDF parameters".to_owned(),
            reason: error.to_string(),
        },
    )?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0_u8; StateKey::LEN];
    argon
        .hash_password_into(passphrase.as_bytes(), &kdf.salt, &mut out)
        .map_err(|error| VaultError::Malformed {
            path: "the vault KDF parameters".to_owned(),
            reason: error.to_string(),
        })?;
    // 再走一次域分隔摘要：派生结果只用于本端状态，不与任何别的用途共用同一段字节。
    Ok(StateKey::from_bytes(
        *meshline_crypto::hash::digest("meshline.vault.passphrase.v1", &[&out]).as_bytes(),
    ))
}

/// 问一次已经设置过的口令。
pub(super) fn prompt_existing() -> Result<String, VaultError> {
    ask("vault passphrase: ")
}

/// 问一次新口令，并要求输两遍。
pub(super) fn prompt_new() -> Result<String, VaultError> {
    let first = ask("new vault passphrase (at least 12 characters): ")?;
    if first.chars().count() < MIN_CHARS {
        return Err(VaultError::PassphraseRequired {
            reason: format!("the new passphrase is shorter than {MIN_CHARS} characters"),
        });
    }
    let second = ask("repeat it: ")?;
    if first != second {
        return Err(VaultError::PassphraseRequired {
            reason: "the two passphrases differ".to_owned(),
        });
    }
    Ok(first)
}

fn ask(label: &str) -> Result<String, VaultError> {
    if !std::io::stdin().is_terminal() {
        return Err(VaultError::PassphraseRequired {
            reason: "standard input is not a terminal".to_owned(),
        });
    }
    eprint!("{label}");
    let text = rpassword::read_password().map_err(|error| VaultError::PassphraseRequired {
        reason: error.to_string(),
    })?;
    eprintln!();
    Ok(text)
}
