//! 设备子密钥的授权登记与吊销（规格「多设备」）。
//!
//! 规格确定的部分在这里落成真实逻辑：新设备须由主密钥授权后才派生自己的子密钥；吊销只作用于
//! 丢失设备的那一把子密钥，本地联系人中已交换的身份公钥不变。还未确定的部分——如何告知对端、
//! 如何在断网直连与链上传播吊销——见规格 §9 第 5 项，由 ADR 定稿。
//!
//! 本模块不持有主密钥，也不做任何签名校验：授权动作发生在端侧主密钥旁，校验算法待 ADR。

use std::collections::BTreeMap;

use meshline_core::DeviceId;

use crate::CryptoError;

/// 一台设备子密钥当前的授权状态。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeviceStatus {
    /// 已被主密钥授权，可用于日常收发。
    Authorized,
    /// 已被吊销，不再可用于通信。
    Revoked,
}

/// 一个身份下所有设备子密钥的授权状态。
#[derive(Debug, Default, Clone)]
pub struct DeviceRegistry {
    devices: BTreeMap<DeviceId, DeviceStatus>,
}

impl DeviceRegistry {
    /// 建立空登记簿。新身份尚无任何已授权设备。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 授权一台设备。重复授权同一设备是幂等的。
    ///
    /// # Errors
    ///
    /// 该设备此前已被吊销时返回 [`CryptoError::DeviceRevoked`]：吊销过的子密钥不会复活，
    /// 设备重新入网须派生一个新子密钥。
    pub fn authorize(&mut self, device: DeviceId) -> Result<DeviceStatus, CryptoError> {
        match self.devices.get(&device) {
            Some(DeviceStatus::Revoked) => Err(CryptoError::DeviceRevoked { device }),
            Some(DeviceStatus::Authorized) => Ok(DeviceStatus::Authorized),
            None => {
                self.devices.insert(device, DeviceStatus::Authorized);
                Ok(DeviceStatus::Authorized)
            }
        }
    }

    /// 吊销一台设备。重复吊销是幂等的，不影响其他设备。
    ///
    /// # Errors
    ///
    /// 登记簿中没有该设备时返回 [`CryptoError::UnknownDevice`]。
    pub fn revoke(&mut self, device: &DeviceId) -> Result<(), CryptoError> {
        match self.devices.get_mut(device) {
            Some(status) => {
                *status = DeviceStatus::Revoked;
                Ok(())
            }
            None => Err(CryptoError::UnknownDevice { device: *device }),
        }
    }

    /// 查询一台设备的状态，未经授权或未登记时返回 `None`。
    #[must_use]
    pub fn status(&self, device: &DeviceId) -> Option<DeviceStatus> {
        self.devices.get(device).copied()
    }

    /// 遍历当前仍可用于通信的设备。
    pub fn authorized_devices(&self) -> impl Iterator<Item = &DeviceId> {
        self.devices
            .iter()
            .filter(|(_, status)| **status == DeviceStatus::Authorized)
            .map(|(device, _)| device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(seed: u8) -> DeviceId {
        DeviceId::from_bytes([seed; DeviceId::LEN])
    }

    #[test]
    fn revoking_one_device_leaves_the_identity_intact() {
        let mut registry = DeviceRegistry::new();
        registry.authorize(device(1)).expect("authorize phone");
        registry.authorize(device(2)).expect("authorize laptop");

        registry.revoke(&device(1)).expect("revoke lost phone");

        assert_eq!(registry.status(&device(1)), Some(DeviceStatus::Revoked));
        assert_eq!(registry.status(&device(2)), Some(DeviceStatus::Authorized));
        let remaining: Vec<_> = registry.authorized_devices().copied().collect();
        assert_eq!(remaining, vec![device(2)]);
    }

    #[test]
    fn revoked_subkey_never_comes_back() {
        let mut registry = DeviceRegistry::new();
        registry.authorize(device(3)).expect("authorize");
        registry.revoke(&device(3)).expect("revoke");

        let error = registry.authorize(device(3)).err();
        assert!(matches!(error, Some(CryptoError::DeviceRevoked { .. })));
        assert_eq!(registry.status(&device(3)), Some(DeviceStatus::Revoked));
    }

    #[test]
    fn authorize_is_idempotent_and_unknown_revoke_fails() {
        let mut registry = DeviceRegistry::new();
        let first = registry.authorize(device(4)).expect("first authorize");
        assert_eq!(first, DeviceStatus::Authorized);
        let again = registry.authorize(device(4)).expect("idempotent authorize");
        assert_eq!(again, DeviceStatus::Authorized);
        let error = registry.revoke(&device(9)).err();
        assert!(matches!(error, Some(CryptoError::UnknownDevice { .. })));
        assert_eq!(registry.status(&device(9)), None);
    }
}
