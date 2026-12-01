// SPDX-License-Identifier: GPL-3.0-or-later
//! 角色与编译进来的能力（规格「统一二进制与角色配置」）。
//!
//! 规格的约束是：角色由配置切换，同一份二进制具备全部能力，不能因为默认是客户端就把转发或存储
//! 从二进制里剔除。因此能力清单是常量，角色只是一组开关。
//!
//! 配置文件的格式未定（规格 §9 第 12 项），这里的 [`RoleConfig`] 只是装配层的内存形状；从文件
//! 读入由 ADR 定稿后补。

use std::collections::BTreeSet;
use std::net::IpAddr;

/// 一个节点可以承担的职责。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Role {
    /// 普通用户设备的默认职责：收发消息、存取文件、维护本地状态。
    Client,
    /// 为他人中继报文。只是可选路径，不因此成为必经枢纽（规格「2. 网络层」）。
    Relay,
    /// 为他人存放分片。不因此获得明文或身份注册权限（规格「4. 存储层」）。
    Storage,
    /// 提供 bootstrap 引导。只用于发现，不因此获得明文或结算特权（规格「节点发现」）。
    Bootstrap,
}

impl Role {
    /// 全部角色，用于遍历与展示。
    pub const ALL: [Self; 4] = [Self::Client, Self::Relay, Self::Storage, Self::Bootstrap];

    /// 该角色是否要求节点具备公网可达地址。
    #[must_use]
    pub const fn needs_public_address(self) -> bool {
        matches!(self, Self::Relay | Self::Storage | Self::Bootstrap)
    }
}

/// 编译进这一份二进制的全部能力。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Capability {
    /// 消息收发与三态状态机。
    Messaging,
    /// 文件的分片存放与重建。
    FileStorage,
    /// 报文转发。
    Relay,
    /// 为他人托管分片。
    Hosting,
    /// 节点发现。
    Discovery,
    /// 贡献事件上报。
    ContributionReporting,
}

impl Capability {
    /// 这份二进制包含的能力。它不随角色变化——角色只决定启用哪些。
    pub const COMPILED_IN: [Self; 6] = [
        Self::Messaging,
        Self::FileStorage,
        Self::Relay,
        Self::Hosting,
        Self::Discovery,
        Self::ContributionReporting,
    ];
}

/// 一个节点的角色开关。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RoleConfig {
    roles: BTreeSet<Role>,
    public_ip: Option<IpAddr>,
}

impl RoleConfig {
    /// 普通用户设备的默认配置：只承担客户端职责。
    ///
    /// 这是唯一不带公网地址的构造方式，与规格「普通用户设备的默认角色是客户端」一致。
    #[must_use]
    pub fn client() -> Self {
        let roles = BTreeSet::from([Role::Client]);
        Self {
            roles,
            public_ip: None,
        }
    }

    /// 自有服务器上的配置：启用公网地址，并承担转发与存储。
    ///
    /// 客户端职责不会被移除：同一份二进制里，客户端能力始终可用。
    #[must_use]
    pub fn server(public_ip: IpAddr) -> Self {
        let roles = BTreeSet::from([Role::Client, Role::Relay, Role::Storage]);
        Self {
            roles,
            public_ip: Some(public_ip),
        }
    }

    /// 追加一个角色。用于只启用转发（或只启用存储）的节点。
    #[must_use]
    pub fn with_role(mut self, role: Role) -> Self {
        self.roles.insert(role);
        self
    }

    /// 移除一个角色。客户端职责不允许被移除。
    #[must_use]
    pub fn without_role(mut self, role: Role) -> Self {
        if role != Role::Client {
            self.roles.remove(&role);
        }
        self
    }

    /// 当前启用的角色。
    #[must_use]
    pub fn roles(&self) -> &BTreeSet<Role> {
        &self.roles
    }

    /// 是否启用了某个角色。
    #[must_use]
    pub fn has(&self, role: Role) -> bool {
        self.roles.contains(&role)
    }

    /// 公网地址，只有服务器类角色才有。
    #[must_use]
    pub fn public_ip(&self) -> Option<IpAddr> {
        self.public_ip
    }
}

impl Default for RoleConfig {
    fn default() -> Self {
        Self::client()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_user_device_is_a_client_only() {
        let config = RoleConfig::default();
        assert_eq!(config.roles().len(), 1);
        assert!(config.has(Role::Client));
        assert!(!config.has(Role::Relay) && !config.has(Role::Storage));
        assert_eq!(config.public_ip(), None);
    }

    #[test]
    fn a_server_adds_relay_and_storage_without_shedding_the_client() {
        let config = RoleConfig::server("203.0.113.7".parse().expect("ip literal"));
        assert!(config.has(Role::Client));
        assert!(config.has(Role::Relay));
        assert!(config.has(Role::Storage));
        assert!(config.public_ip().is_some());
    }

    #[test]
    fn the_client_role_cannot_be_switched_off() {
        let config = RoleConfig::client().without_role(Role::Client);
        assert!(config.has(Role::Client));
    }

    #[test]
    fn every_capability_is_compiled_into_the_single_binary() {
        let client = RoleConfig::client();
        assert!(!client.has(Role::Relay));
        assert!(Capability::COMPILED_IN.contains(&Capability::Relay));
        assert!(Capability::COMPILED_IN.contains(&Capability::Hosting));
        assert_eq!(Capability::COMPILED_IN.len(), 6);
    }

    #[test]
    fn relay_only_and_storage_only_nodes_are_the_same_binary() {
        let ip = "203.0.113.9".parse().expect("ip literal");
        let relay_only = RoleConfig::server(ip).without_role(Role::Storage);
        let storage_only = RoleConfig::server(ip).without_role(Role::Relay);
        assert!(relay_only.has(Role::Relay) && !relay_only.has(Role::Storage));
        assert!(storage_only.has(Role::Storage) && !storage_only.has(Role::Relay));
    }
}
