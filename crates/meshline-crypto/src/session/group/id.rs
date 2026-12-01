// SPDX-License-Identifier: GPL-3.0-or-later
//! 分组标识。

use crate::{hash, identity::IdentityPublic};

/// 分组标识。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct GroupId([u8; 32]);

impl GroupId {
    /// 由创建者身份与群名派生；同名不同群的群主会得到不同标识。
    #[must_use]
    pub fn derive(creator: &IdentityPublic, name: &str) -> Self {
        let digest = hash::digest(
            "meshline.group.id.v1",
            &[creator.id().as_bytes(), name.as_bytes()],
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
