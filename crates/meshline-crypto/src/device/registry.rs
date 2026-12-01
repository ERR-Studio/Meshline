// SPDX-License-Identifier: GPL-3.0-or-later
//! 设备登记簿：一个身份下哪些设备子密钥当前可用。
//!
//! 登记簿只接受两种东西：主密钥签名的授权记录与吊销记录。它负责的检查有四条：记录确实由
//! 该身份的主密钥签名、记录序号严格向前、设备授权仍在 90 天有效期内（ADR-0006）、已吊销的
//! 设备不再通过任何校验。规格 C-DEV-1 的「未授权设备没有任何收发入口」落在
//! [`DeviceRegistry::verify_device_signature`]。

use alloc::collections::{BTreeMap, VecDeque};

use meshline_core::{DeviceId, IdentityId};

use crate::{
    device::{
        authorization::{DeviceAuthorization, NONCE_LEN},
        descriptor::DeviceDescriptor,
        revocation::Revocation,
    },
    error::{CryptoError, Result},
    identity::IdentityPublic,
};

/// 一台设备子密钥当前的授权状态。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeviceStatus {
    /// 已被主密钥授权，可用于日常收发。
    Authorized,
    /// 已被吊销，不再可用于通信。
    Revoked,
}

/// 记住多少个最近见过的随机数，用于识别近期记录被原样重放。
const NONCE_WINDOW: usize = 64;

#[derive(Clone, Copy, Debug)]
struct DeviceEntry {
    status: DeviceStatus,
    descriptor: DeviceDescriptor,
    valid_until_ms: u64,
}

/// 一个身份下所有设备子密钥的授权状态。
#[derive(Debug, Default, Clone)]
pub struct DeviceRegistry {
    identity: Option<IdentityId>,
    devices: BTreeMap<DeviceId, DeviceEntry>,
    highest_sequence: Option<u64>,
    recent_nonces: VecDeque<[u8; NONCE_LEN]>,
}

impl DeviceRegistry {
    /// 建立空登记簿。新身份尚无任何已授权设备。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记簿当前绑定的身份，尚未接收任何记录时为 `None`。
    #[must_use]
    pub const fn identity(&self) -> Option<IdentityId> {
        self.identity
    }

    /// 接受一份设备授权记录；`now_ms` 是端侧当前时间，用来判断 90 天有效期。
    ///
    /// 重复提交同一份记录会因序号未前进而被拒绝；同一设备再次授权是幂等的。
    ///
    /// # Errors
    ///
    /// 记录所属身份与本登记簿不同返回 [`CryptoError::WrongIdentity`]；签名不符返回
    /// [`CryptoError::InvalidSignature`]；已过期返回 [`CryptoError::AuthorizationExpired`]；
    /// 重放返回 [`CryptoError::Replay`] 或 [`CryptoError::SequenceOutOfOrder`]；
    /// 该设备此前已被吊销时返回 [`CryptoError::DeviceRevoked`]。
    pub fn authorize(
        &mut self,
        record: &DeviceAuthorization,
        identity: &IdentityPublic,
        now_ms: u64,
    ) -> Result<DeviceStatus> {
        self.check_identity(identity)?;
        record.verify_at(identity, now_ms)?;
        self.check_sequence(record.sequence(), record.nonce())?;
        if self.devices.get(&record.device()).map(|entry| entry.status)
            == Some(DeviceStatus::Revoked)
        {
            return Err(CryptoError::DeviceRevoked {
                device: record.device(),
            });
        }
        self.bind_identity(identity);
        self.commit_sequence(record.sequence(), record.nonce());
        self.devices.insert(
            record.device(),
            DeviceEntry {
                status: DeviceStatus::Authorized,
                descriptor: *record.device_descriptor(),
                valid_until_ms: record.valid_until_ms(),
            },
        );
        Ok(DeviceStatus::Authorized)
    }

    /// 接受一份吊销记录。吊销没有有效期，因此不需要时间参数。
    ///
    /// # Errors
    ///
    /// 身份不符、签名不符、重放同 [`Self::authorize`]；登记簿中没有该设备时返回
    /// [`CryptoError::UnknownDevice`]。
    pub fn revoke(&mut self, record: &Revocation, identity: &IdentityPublic) -> Result<()> {
        self.check_identity(identity)?;
        record.verify(identity)?;
        self.check_sequence(record.sequence(), record.nonce())?;
        if !self.devices.contains_key(&record.device()) {
            return Err(CryptoError::UnknownDevice {
                device: record.device(),
            });
        }
        self.bind_identity(identity);
        self.commit_sequence(record.sequence(), record.nonce());
        if let Some(entry) = self.devices.get_mut(&record.device()) {
            entry.status = DeviceStatus::Revoked;
        }
        Ok(())
    }

    /// 只检查、不改状态：被拒的记录不能把身份绑死。
    fn check_identity(&self, identity: &IdentityPublic) -> Result<()> {
        match self.identity {
            Some(bound) if bound != identity.id() => Err(CryptoError::WrongIdentity),
            _ => Ok(()),
        }
    }

    /// 记录通过全部校验后才绑定身份；登记簿只认第一份被接受的记录。
    fn bind_identity(&mut self, identity: &IdentityPublic) {
        if self.identity.is_none() {
            self.identity = Some(identity.id());
        }
    }

    /// 只检查、不改状态：失败的记录不能吃掉序号或随机数。
    fn check_sequence(&self, sequence: u64, nonce: &[u8; NONCE_LEN]) -> Result<()> {
        if self.recent_nonces.contains(nonce) {
            return Err(CryptoError::Replay {
                what: "record nonce already seen",
            });
        }
        if let Some(highest) = self.highest_sequence
            && sequence <= highest
        {
            return Err(CryptoError::SequenceOutOfOrder {
                highest,
                got: sequence,
            });
        }
        Ok(())
    }

    /// 在全部检查通过之后提交序号与随机数。
    fn commit_sequence(&mut self, sequence: u64, nonce: &[u8; NONCE_LEN]) {
        self.highest_sequence = Some(sequence);
        if self.recent_nonces.len() == NONCE_WINDOW {
            self.recent_nonces.pop_front();
        }
        self.recent_nonces.push_back(*nonce);
    }

    /// 确认一台设备此刻仍在授权期内且未吊销。
    ///
    /// 会话建立前必须过这一关：对方的设备清单只能说明「曾经授权过」，吊销与过期只有登记簿
    /// 知道（C-DEV-1、ADR-0006）。
    ///
    /// # Errors
    ///
    /// 未登记返回 [`CryptoError::UnknownDevice`]，已吊销返回 [`CryptoError::DeviceRevoked`]，
    /// 已过期返回 [`CryptoError::AuthorizationExpired`]。
    pub fn require_active(&self, device: &DeviceId, now_ms: u64) -> Result<()> {
        let entry = self
            .devices
            .get(device)
            .ok_or(CryptoError::UnknownDevice { device: *device })?;
        match entry.status {
            DeviceStatus::Revoked => Err(CryptoError::DeviceRevoked { device: *device }),
            DeviceStatus::Authorized if now_ms > entry.valid_until_ms => {
                Err(CryptoError::AuthorizationExpired {
                    valid_until_ms: entry.valid_until_ms,
                })
            }
            DeviceStatus::Authorized => Ok(()),
        }
    }

    /// 查询一台设备的状态，未登记时返回 `None`。
    #[must_use]
    pub fn status(&self, device: &DeviceId) -> Option<DeviceStatus> {
        self.devices.get(device).map(|entry| entry.status)
    }

    /// 一台设备的描述，未登记时返回 `None`。
    #[must_use]
    pub fn device_descriptor(&self, device: &DeviceId) -> Option<&DeviceDescriptor> {
        self.devices.get(device).map(|entry| &entry.descriptor)
    }

    /// 一台设备的授权截止时刻，未登记时返回 `None`。
    #[must_use]
    pub fn valid_until_ms(&self, device: &DeviceId) -> Option<u64> {
        self.devices.get(device).map(|entry| entry.valid_until_ms)
    }

    /// 遍历当前仍可用于通信的设备。
    pub fn authorized_devices(&self) -> impl Iterator<Item = &DeviceId> {
        self.devices
            .iter()
            .filter(|(_, entry)| entry.status == DeviceStatus::Authorized)
            .map(|(device, _)| device)
    }

    /// 遍历当前仍可用于通信的设备描述。
    pub fn authorized_descriptors(&self) -> impl Iterator<Item = &DeviceDescriptor> {
        self.devices
            .iter()
            .filter(|(_, entry)| entry.status == DeviceStatus::Authorized)
            .map(|(_, entry)| &entry.descriptor)
    }

    /// 校验一条由某台设备签出的日常消息。
    ///
    /// 这是收发路径上唯一的入口检查：未登记、已吊销、已过有效期的设备都不通过。
    ///
    /// # Errors
    ///
    /// 设备未登记返回 [`CryptoError::UnknownDevice`]，已吊销返回
    /// [`CryptoError::DeviceRevoked`]，已过期返回 [`CryptoError::AuthorizationExpired`]，
    /// 签名不符返回 [`CryptoError::InvalidSignature`]。
    pub fn verify_device_signature(
        &self,
        device: &DeviceId,
        message: &[u8],
        signature: &[u8; 64],
        now_ms: u64,
    ) -> Result<()> {
        self.require_active(device, now_ms)?;
        match self.devices.get(device) {
            Some(entry) => entry.descriptor.verify(message, signature),
            None => Err(CryptoError::UnknownDevice { device: *device }),
        }
    }
}
