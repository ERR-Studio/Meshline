// SPDX-License-Identifier: GPL-3.0-or-later
//! 测试共用的装配：身份、设备、联系人邀请与会话两端。

#![allow(dead_code)]

use meshline_crypto::{
    DeviceKeys, Identity, IdentityPublic, Seed, contact::ContactOffer, device::DeviceAuthorization,
    device::DeviceRegistry, device::DeviceStatus,
};

/// 测试统一使用的「现在」：授权记录都按它签发，因此不会意外过期。
pub const TEST_NOW: u64 = 1_700_000_000_000;

/// 一个身份加两台设备的固定测试装置；种子是固定的，因此结果可重现。
pub struct Fixture {
    /// 主密钥身份。
    pub identity: Identity,
    /// 手机。
    pub phone: DeviceKeys,
    /// 笔记本。
    pub laptop: DeviceKeys,
    /// 另一台设备的登记簿副本（模拟联系人侧）。
    pub registry: DeviceRegistry,
    /// 下一次签发要用的序号。
    pub sequence: u64,
}

impl Fixture {
    /// 建立装置：授权手机与笔记本，序号从 1 开始。
    pub fn new() -> Self {
        Self::with_seed(0)
    }

    /// 用不同种子建立装置，得到互不相同的身份与设备。
    pub fn with_seed(seed: u8) -> Self {
        let identity = Identity::from_seed(&Seed::from_bytes([11u8.wrapping_add(seed); Seed::LEN]));
        let phone = DeviceKeys::from_seed(&Seed::from_bytes([21u8.wrapping_add(seed); Seed::LEN]));
        let laptop = DeviceKeys::from_seed(&Seed::from_bytes([31u8.wrapping_add(seed); Seed::LEN]));
        let mut fixture = Self {
            identity,
            phone,
            laptop,
            registry: DeviceRegistry::new(),
            sequence: 1,
        };
        fixture.authorize_phone();
        fixture.authorize_laptop();
        fixture
    }

    fn next_sequence(&mut self) -> u64 {
        let sequence = self.sequence;
        self.sequence += 1;
        sequence
    }

    /// 授权手机。
    pub fn authorize_phone(&mut self) {
        let sequence = self.next_sequence();
        let record = DeviceAuthorization::issue_with_nonce(
            &self.identity,
            self.phone.public().descriptor(),
            "phone",
            sequence,
            TEST_NOW,
            [1u8; 16],
        )
        .expect("label fits");
        assert_eq!(
            self.registry
                .authorize(&record, self.identity.public(), TEST_NOW)
                .expect("authorize phone"),
            DeviceStatus::Authorized
        );
    }

    /// 授权笔记本。
    pub fn authorize_laptop(&mut self) {
        let sequence = self.next_sequence();
        let record = DeviceAuthorization::issue_with_nonce(
            &self.identity,
            self.laptop.public().descriptor(),
            "laptop",
            sequence,
            TEST_NOW,
            [2u8; 16],
        )
        .expect("label fits");
        assert_eq!(
            self.registry
                .authorize(&record, self.identity.public(), TEST_NOW)
                .expect("authorize laptop"),
            DeviceStatus::Authorized
        );
    }

    /// 下一次授权用的序号。
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// 以本身份的设备构造一条联系人邀请。
    pub fn offer(&self, identity: &Identity, devices: &[&DeviceKeys], name: &str) -> ContactOffer {
        let nonce = [9u8; 16];
        ContactOffer::new(
            *identity.public(),
            name,
            devices
                .iter()
                .map(|device| *device.public().descriptor())
                .collect(),
            nonce,
        )
        .expect("offer fits")
    }
}

impl Fixture {
    /// 本身份的联系人邀请（含已授权设备）。
    pub fn contact(&self, name: &str) -> ContactOffer {
        self.offer(&self.identity, &[&self.phone, &self.laptop], name)
    }
}

/// 另一个身份，用来测跨身份的拒绝路径。
pub fn stranger(seed: u8) -> Identity {
    Identity::from_seed(&Seed::from_bytes([seed; Seed::LEN]))
}

/// 身份的公开形态。
pub fn public_of(identity: &Identity) -> IdentityPublic {
    *identity.public()
}
