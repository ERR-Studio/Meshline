// SPDX-License-Identifier: GPL-3.0-or-later
//! 对端的信任视图：会话建立前必须拿到的三样东西。
//!
//! 一条 hello 只能证明「某个设备签了这些字节」。它不能证明「那个身份授权了这台设备」，更不能
//! 证明「那台设备现在仍然有效」——吊销与 90 天有效期只有登记簿知道（C-DEV-1、ADR-0006）。
//! 所以建立会话必须同时给出：
//!
//! - 联系人邀请（`ContactOffer`）：线下交换时记下的身份与设备清单；
//! - 设备登记簿（`DeviceRegistry`）：该身份最近同步过来的授权与吊销记录；
//! - 当前时间：用来判断有效期。
//!
//! 三者都过，才允许解封装并返回会话。

use crate::{
    contact::ContactOffer,
    device::DeviceRegistry,
    error::{CryptoError, Result},
    session::prekey::PrekeyBundle,
};

/// 建立会话时对对方的信任判断。
pub struct PeerTrust<'a> {
    contact: &'a ContactOffer,
    registry: &'a DeviceRegistry,
    now_ms: u64,
}

impl<'a> PeerTrust<'a> {
    /// 绑定联系人邀请、设备登记簿与当前时间。
    #[must_use]
    pub const fn new(contact: &'a ContactOffer, registry: &'a DeviceRegistry, now_ms: u64) -> Self {
        Self {
            contact,
            registry,
            now_ms,
        }
    }

    /// 校验一份预共享包确实属于这个已交换的联系人，且其设备此刻仍然有效。
    ///
    /// # Errors
    ///
    /// 身份不一致、设备不在邀请里、设备未登记、已吊销或已过期时返回错误。
    pub fn check(&self, bundle: &PrekeyBundle) -> Result<()> {
        bundle.verify_against(self.contact)?;
        if self.registry.identity() != Some(self.contact.identity().id()) {
            return Err(CryptoError::WrongIdentity);
        }
        self.registry
            .require_active(&bundle.device().id(), self.now_ms)
    }
}

impl core::fmt::Debug for PeerTrust<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PeerTrust")
            .field("contact", &self.contact.identity().id())
            .field("now_ms", &self.now_ms)
            .finish_non_exhaustive()
    }
}
