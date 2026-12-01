// SPDX-License-Identifier: GPL-3.0-or-later
//! 本地联系人簿：收件寻址、封装寻址、内层签名校验与设备授权状态的唯一来源。
//!
//! 每一台已知设备都带着它所属身份的设备登记簿副本，因此「这台设备此刻还有效吗」可以在端侧
//! 回答：未登记、已吊销或授权已过期（ADR-0006 的 90 天）的设备既收不到新密文，也发不出能
//! 被受理的报文（C-DEV-1、C-DEV-3）。联系人在端侧，不上传、不查询云端目录（C-ID-1）。

use std::collections::BTreeMap;

use meshline_core::{DeviceId, IdentityId};
use meshline_crypto::device::DeviceRegistry;
use meshline_crypto::{DevicePublicKeys, IdentityPublic};

use crate::error::MessageError;

/// 一台已知设备：所属身份公钥、设备公开材料，以及该身份的设备登记簿。
#[derive(Clone, Debug)]
pub struct KnownDevice {
    identity: IdentityPublic,
    keys: DevicePublicKeys,
    registry: DeviceRegistry,
}

impl KnownDevice {
    /// 设备所属身份。
    #[must_use]
    pub const fn identity(&self) -> &IdentityPublic {
        &self.identity
    }

    /// 设备公开材料。
    #[must_use]
    pub const fn keys(&self) -> &DevicePublicKeys {
        &self.keys
    }
}

/// 本地联系人簿。
#[derive(Debug, Default, Clone)]
pub struct DeviceBook {
    by_device: BTreeMap<DeviceId, KnownDevice>,
}

impl DeviceBook {
    /// 建立空簿。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一台已知设备，连同它所属身份的设备登记簿。
    pub fn insert(
        &mut self,
        identity: IdentityPublic,
        keys: DevicePublicKeys,
        registry: DeviceRegistry,
    ) {
        self.by_device.insert(
            keys.id(),
            KnownDevice {
                identity,
                keys,
                registry,
            },
        );
    }

    /// 按设备标识取回登记项。
    #[must_use]
    pub fn entry(&self, id: &DeviceId) -> Option<&KnownDevice> {
        self.by_device.get(id)
    }

    /// 按设备标识取回设备材料。
    #[must_use]
    pub fn device(&self, id: &DeviceId) -> Option<&DevicePublicKeys> {
        self.by_device.get(id).map(|known| &known.keys)
    }

    /// 按设备标识取回它所属身份的公钥形态。
    #[must_use]
    pub fn identity(&self, id: &DeviceId) -> Option<&IdentityPublic> {
        self.by_device.get(id).map(|known| &known.identity)
    }

    /// 按设备标识取回它所属的身份。
    #[must_use]
    pub fn identity_of(&self, id: &DeviceId) -> Option<IdentityId> {
        self.by_device.get(id).map(|known| known.identity.id())
    }

    /// 某身份在本端已知的全部设备，连同身份公钥一起给出（封装要两样都用）。
    #[must_use]
    pub fn devices_of(&self, identity: &IdentityId) -> Vec<(&IdentityPublic, &DevicePublicKeys)> {
        self.by_device
            .values()
            .filter(|known| known.identity.id() == *identity)
            .map(|known| (&known.identity, &known.keys))
            .collect()
    }

    /// 该身份在本端已知的全部设备标识。
    #[must_use]
    pub fn device_ids_of(&self, identity: &IdentityId) -> Vec<DeviceId> {
        self.by_device
            .values()
            .filter(|known| known.identity.id() == *identity)
            .map(|known| known.keys.id())
            .collect()
    }

    /// 设备此刻是否仍然可用：已登记、未吊销、授权未过期。
    ///
    /// # Errors
    ///
    /// 设备不在联系人簿，或登记簿判定它未登记 / 已吊销 / 已过期时返回错误。
    pub fn require_active(&self, device: &DeviceId, now_ms: u64) -> Result<(), MessageError> {
        let known = self
            .by_device
            .get(device)
            .ok_or(MessageError::UnknownDevice { device: *device })?;
        Ok(known.registry.require_active(device, now_ms)?)
    }
}
