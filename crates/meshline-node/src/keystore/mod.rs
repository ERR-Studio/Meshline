// SPDX-License-Identifier: GPL-3.0-or-later
//! 身份落盘：主密钥种子与设备子密钥种子（`B5`、`C-DEV-1`、ADR-0013 §3）。
//!
//! 三条硬规则：
//!
//! - 文件权限必须是 `0600`。世界可读或组可读的密钥文件直接拒绝启动。
//! - 文件内容是 [`crate::vault`] 的密文：拿不到设备密钥就读不出种子。
//! - 文件不存在时**报错**，绝不悄悄生成一份新身份——那会让用户在一夜之间丢掉全部会话，而界面上
//!   看起来一切正常。
//! - 密钥只以种子形式落盘，出来时立刻变成 `meshline-crypto` 的类型；本模块不复制任何密码学。

mod file;
mod open;

use std::path::{Path, PathBuf};

use meshline_crypto::device::DeviceAuthorization;
use meshline_crypto::{DeviceKeys, Identity, Seed};

pub use file::KeystoreError;

/// 一份可用的本地身份：主密钥、本设备的子密钥，以及它们的授权记录。
pub struct Keystore {
    path: PathBuf,
    identity: Identity,
    device: DeviceKeys,
    device_seed: [u8; Seed::LEN],
    node_seed: [u8; Seed::LEN],
    label: String,
    issued_at_ms: u64,
    nonce: [u8; 16],
}

impl Keystore {
    /// 密钥文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 主密钥身份。只在授权设备、签发频道信封与装配封装器时使用。
    #[must_use]
    pub const fn identity(&self) -> &Identity {
        &self.identity
    }

    /// 本设备子密钥。
    #[must_use]
    pub const fn device(&self) -> &DeviceKeys {
        &self.device
    }

    /// 再派生一份同样的设备子密钥。
    ///
    /// 设备密钥不可克隆，而消息服务要独占一份、封装器与装配层各要一份；同一份种子派生出的
    /// 是同一把钥匙，所以这不是把密钥复制到别处，而是把同一个派生再跑一次。
    #[must_use]
    pub fn device_copy(&self) -> DeviceKeys {
        DeviceKeys::from_seed(&Seed::from_bytes(self.device_seed))
    }

    /// 本设备的授权记录。种子固定，因此每次启动重建的是同一份字节。
    ///
    /// # Errors
    ///
    /// 设备标签过长时返回错误（标签来自配置里的 `profile_name`）。
    pub fn authorization(&self) -> Result<DeviceAuthorization, KeystoreError> {
        DeviceAuthorization::issue_with_nonce(
            &self.identity,
            self.device.public().descriptor(),
            &self.label,
            1,
            self.issued_at_ms,
            self.nonce,
        )
        .map_err(|error| KeystoreError::Malformed {
            path: self.path.display().to_string(),
            reason: format!("cannot rebuild the device authorization: {error}"),
        })
    }

    /// 传输身份的种子：它决定节点标识，因此必须与身份一起落盘，重启后才不会换一个节点标识。
    #[must_use]
    pub const fn node_seed(&self) -> &[u8; Seed::LEN] {
        &self.node_seed
    }

    /// 设备标签。
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }
}
