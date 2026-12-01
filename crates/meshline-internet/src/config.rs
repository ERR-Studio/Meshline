// SPDX-License-Identifier: GPL-3.0-or-later
//! 互联网通道的启动配置（规格「2. 网络层」、`C-ROLE-3`）。
//!
//! 角色是配置，不是编译特性：中继能力始终编进同一份二进制，是否**提供**中继、是否在某个中继上
//! **预留**位置，全部由这里的 [`RelayMode`] 决定（`C-ROLE-2`、`C-ROLE-4`）。

use std::time::Duration;

use libp2p::Multiaddr;

use crate::dht::DhtConfig;
use crate::policy::DialPolicy;

/// 单帧默认上限。64 KiB 是 QUIC 单流一次写入的合理上界，且远小于任何链路的内存预算。
pub const DEFAULT_MAX_FRAME: usize = 64 * 1024;

/// 连接保活：空闲连接在这么久之后才允许被连接管理器回收。
///
/// 打洞换来的直连很贵，不能因为应用层一时没话说就被丢掉，所以它明显长于一次打洞的超时。
pub const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(300);

/// 中继角色。
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RelayMode {
    /// 既不做中继服务器，也不在别处预留位置。
    ///
    /// 仍然可以**拨**一个已经知道的 circuit 地址（它是回退路径），只是不主动占用中继资源。
    Disabled,
    /// 在给定的中继上预留位置，让别人能经它找到本端。
    ///
    /// 地址形如 `/ip4/…/tcp/…/p2p/<relay>`。
    Client {
        /// 要预留的中继。
        reserves_on: Vec<Multiaddr>,
    },
    /// 提供服务：接受 circuit 与预留，并对外声明自己的公网地址。
    ///
    /// 只有显式配置了公网地址的节点才会进入这个状态（`C-ROLE-3`）。
    Server {
        /// 对外声明的公网地址。
        public_address: Multiaddr,
    },
}

/// 启动一条互联网通道所需的全部参数。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InternetConfig {
    /// 监听的地址；空列表表示只做主动拨号，不接受任何入站连接。
    pub listen: Vec<Multiaddr>,
    /// 中继角色。
    pub relay: RelayMode,
    /// 打洞与回退的时序参数（ADR-0004 默认值，可覆盖）。
    pub policy: DialPolicy,
    /// 单帧上限。
    pub max_frame: usize,
    /// DHT 参数（ADR-0012）。
    pub dht: DhtConfig,
}

impl InternetConfig {
    /// 只拨号、不监听、不碰中继的最小配置。
    #[must_use]
    pub fn outgoing_only() -> Self {
        Self {
            listen: Vec::new(),
            relay: RelayMode::Disabled,
            policy: DialPolicy::default(),
            max_frame: DEFAULT_MAX_FRAME,
            dht: DhtConfig::default(),
        }
    }

    /// 在给定地址上监听，其余取默认值。
    #[must_use]
    pub fn listening(listen: Vec<Multiaddr>) -> Self {
        Self {
            listen,
            ..Self::outgoing_only()
        }
    }

    /// 覆盖中继角色。
    #[must_use]
    pub fn with_relay(mut self, relay: RelayMode) -> Self {
        self.relay = relay;
        self
    }

    /// 覆盖时序参数。
    #[must_use]
    pub fn with_policy(mut self, policy: DialPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// 覆盖 DHT 参数。
    #[must_use]
    pub fn with_dht(mut self, dht: DhtConfig) -> Self {
        self.dht = dht;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_role_is_a_plain_client() {
        let config = InternetConfig::outgoing_only();
        assert_eq!(config.relay, RelayMode::Disabled);
        assert!(config.listen.is_empty());
        assert_eq!(config.policy, DialPolicy::default());
        assert_eq!(config.max_frame, DEFAULT_MAX_FRAME);
    }

    #[test]
    fn a_relay_server_has_to_be_asked_for_explicitly_with_a_public_address() {
        let config =
            InternetConfig::listening(vec!["/ip4/0.0.0.0/tcp/4001".parse().expect("addr")])
                .with_relay(RelayMode::Server {
                    public_address: "/ip4/203.0.113.7/tcp/4001".parse().expect("addr"),
                });
        match config.relay {
            RelayMode::Server { public_address } => {
                assert!(public_address.to_string().contains("203.0.113.7"));
            }
            other => panic!("expected an explicitly enabled relay server, got {other:?}"),
        }
    }

    #[test]
    fn keepalive_outlives_a_hole_punch_attempt() {
        assert!(IDLE_CONNECTION_TIMEOUT > DialPolicy::default().direct_timeout);
    }
}
