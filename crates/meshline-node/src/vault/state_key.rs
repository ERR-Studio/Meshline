// SPDX-License-Identifier: GPL-3.0-or-later
//! 设备密钥与它的两条封装：一整份文件、一条追加记录。
//!
//! 算法由 ADR-0006 定案：XChaCha20-Poly1305、192 位随机 nonce、BLAKE3 派生。这里不复制任何原语，
//! 只是把 `meshline-crypto` 已经在用的同一套算法接到本端文件上。
//!
//! 两种封装都带附加认证数据（用途名），并且每一份的密钥都由（设备密钥，用途）派生。所以密文既
//! 不能跨文件搬用，也不能被截断或改写而不被发现。

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};

use super::error::VaultError;
use super::format::{self, HEADER_LEN, NONCE_LEN, TAG_LEN};

/// 一把设备密钥。它只活在内存里：盘上留给它的是密钥库条目或口令派生的结果。
#[derive(Clone)]
pub struct StateKey([u8; 32]);

impl StateKey {
    /// 密钥宽度，单位字节。
    pub const LEN: usize = 32;

    /// 由原始字节构造。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; Self::LEN]) -> Self {
        Self(bytes)
    }

    /// 由操作系统随机源生成一把新密钥。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回 [`VaultError::Random`]。
    pub fn generate() -> Result<Self, VaultError> {
        let mut bytes = [0_u8; Self::LEN];
        getrandom::fill(&mut bytes).map_err(|_| VaultError::Random)?;
        Ok(Self(bytes))
    }

    /// 借出密钥字节。只应交给密钥库这样的存放面，调用方不得把它写进日志或错误。
    #[must_use]
    pub fn expose(&self) -> &[u8; Self::LEN] {
        &self.0
    }

    /// 封一整份文件：头部（魔数、版本、随机 nonce）加一段 AEAD 密文。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回错误。
    pub fn seal_file(&self, purpose: &str, plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
        let nonce = random_nonce()?;
        let sealed = self.aead(purpose, &nonce, plaintext, format::file_aad(purpose))?;
        let mut out = Vec::with_capacity(HEADER_LEN + sealed.len());
        out.extend_from_slice(&format::MAGIC);
        out.push(format::VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// 打开一整份封过的文件。
    ///
    /// # Errors
    ///
    /// 不是封盘布局、版本不认识、或认证失败时返回错误。认证失败既可能是被改过，也可能是拿错了
    /// 钥匙——`Vault` 有元数据里的检查值，可以把两者分开。
    pub fn open_file(&self, purpose: &str, sealed: &[u8]) -> Result<Vec<u8>, VaultError> {
        if !format::is_sealed(sealed) {
            return Err(VaultError::NotSealed {
                path: purpose.to_owned(),
            });
        }
        let body = sealed
            .get(HEADER_LEN..)
            .ok_or_else(|| VaultError::Tampered {
                path: purpose.to_owned(),
            })?;
        let nonce = nonce_at(sealed, format::MAGIC.len() + 1, purpose)?;
        self.open(purpose, &nonce, body, format::file_aad(purpose))
    }

    /// 封一条追加记录：只带随机 nonce 与密文，外面由日志自己套帧。
    ///
    /// # Errors
    ///
    /// 随机源不可用时返回错误。
    pub fn seal_record(&self, purpose: &str, plaintext: &[u8]) -> Result<Vec<u8>, VaultError> {
        let nonce = random_nonce()?;
        let sealed = self.aead(purpose, &nonce, plaintext, format::record_aad(purpose))?;
        let mut out = Vec::with_capacity(NONCE_LEN + sealed.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// 打开一条封过的记录。
    ///
    /// # Errors
    ///
    /// 记录短于 nonce + 认证标签，或认证失败时返回错误。
    pub fn open_record(&self, purpose: &str, record: &[u8]) -> Result<Vec<u8>, VaultError> {
        if record.len() < NONCE_LEN + TAG_LEN {
            return Err(VaultError::Tampered {
                path: purpose.to_owned(),
            });
        }
        let nonce = nonce_at(record, 0, purpose)?;
        self.open(
            purpose,
            &nonce,
            &record[NONCE_LEN..],
            format::record_aad(purpose),
        )
    }

    fn aead(
        &self,
        purpose: &str,
        nonce: &[u8; NONCE_LEN],
        plaintext: &[u8],
        aad: Vec<u8>,
    ) -> Result<Vec<u8>, VaultError> {
        let key = format::purpose_key(&self.0, purpose);
        XChaCha20Poly1305::new(Key::from_slice(&key))
            .encrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| VaultError::Tampered {
                path: purpose.to_owned(),
            })
    }

    fn open(
        &self,
        purpose: &str,
        nonce: &[u8; NONCE_LEN],
        ciphertext: &[u8],
        aad: Vec<u8>,
    ) -> Result<Vec<u8>, VaultError> {
        let key = format::purpose_key(&self.0, purpose);
        XChaCha20Poly1305::new(Key::from_slice(&key))
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| VaultError::Tampered {
                path: purpose.to_owned(),
            })
    }
}

impl std::fmt::Debug for StateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StateKey(<redacted>)")
    }
}

fn random_nonce() -> Result<[u8; NONCE_LEN], VaultError> {
    let mut nonce = [0_u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| VaultError::Random)?;
    Ok(nonce)
}

fn nonce_at(bytes: &[u8], offset: usize, purpose: &str) -> Result<[u8; NONCE_LEN], VaultError> {
    let mut nonce = [0_u8; NONCE_LEN];
    let slice = bytes
        .get(offset..offset + NONCE_LEN)
        .ok_or_else(|| VaultError::Tampered {
            path: purpose.to_owned(),
        })?;
    nonce.copy_from_slice(slice);
    Ok(nonce)
}
