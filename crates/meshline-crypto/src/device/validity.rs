// SPDX-License-Identifier: GPL-3.0-or-later
//! 设备授权的有效期策略（ADR-0006）。
//!
//! 吊销无法及时送达对端时，最长暴露窗口就是这个有效期；因此校验方必须按时间判断，
//! 而不是只在授权那一刻检查一次。

use crate::{
    device::authorization::DeviceAuthorization,
    error::{CryptoError, Result},
    identity::IdentityPublic,
};

/// 设备授权的有效期：90 天（ADR-0006）。
pub const AUTHORIZATION_VALIDITY_MS: u64 = 90 * 24 * 60 * 60 * 1000;

impl DeviceAuthorization {
    /// 记录仍然有效的截止时刻，Unix 毫秒。
    #[must_use]
    pub const fn valid_until_ms(&self) -> u64 {
        self.issued_at_ms()
            .saturating_add(AUTHORIZATION_VALIDITY_MS)
    }

    /// 在给定时刻是否仍在有效期内。
    #[must_use]
    pub const fn is_valid_at(&self, now_ms: u64) -> bool {
        now_ms <= self.valid_until_ms()
    }

    /// 校验签名与有效期。
    ///
    /// # Errors
    ///
    /// 除 [`DeviceAuthorization::verify`] 的错误外，`now_ms` 超过有效期时返回
    /// [`CryptoError::AuthorizationExpired`]。
    pub fn verify_at(&self, identity: &IdentityPublic, now_ms: u64) -> Result<()> {
        self.verify(identity)?;
        if now_ms > self.valid_until_ms() {
            return Err(CryptoError::AuthorizationExpired {
                valid_until_ms: self.valid_until_ms(),
            });
        }
        Ok(())
    }
}
