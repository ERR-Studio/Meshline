// SPDX-License-Identifier: GPL-3.0-or-later
//! 频道标识：由所有者身份与频道名派生。

use crate::{hash, identity::IdentityPublic};

/// 频道标识。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct ChannelId([u8; 32]);

impl ChannelId {
    /// 由所有者身份与频道名派生。
    #[must_use]
    pub fn derive(owner: &IdentityPublic, name: &str) -> Self {
        let digest = hash::digest(
            "meshline.channel.id.v1",
            &[owner.id().as_bytes(), name.as_bytes()],
        );
        Self(*digest.as_bytes())
    }

    /// 由原始字节构造。
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// 原始字节。
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}
