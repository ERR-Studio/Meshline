// SPDX-License-Identifier: GPL-3.0-or-later
//! 从配置造出互联网通道的参数（ADR-0013、ADR-0004、`C-NET-1`）。
//!
//! 角色在这里第一次变成行为：`roles` 里有 `relay` 才可能提供中继，没有就是纯客户端，别人向它
//! 预留位置会被拒绝。监听地址来自 `network.public_addresses`；没声明时退回按
//! `[transport.internet]` 的端口监听全部接口。

use libp2p::Multiaddr;
use libp2p::identity::Keypair;
use meshline_core::NodeId;
use meshline_internet::{DhtConfig, DialPolicy, InternetConfig, RelayMode, endpoint_of};

mod shared;

use meshline_transport::PeerAddr;
pub use shared::SharedChannel;

use crate::NodeError;
use crate::config::{ChannelName, NodeConfig};
use crate::contacts::Contact;
use crate::keystore::Keystore;
use crate::roles::Role;

/// 传输身份的节点标识。
///
/// # Errors
///
/// 种子不能构成 ed25519 身份时返回错误（32 字节总能构成，所以这条实际不可达，保留是因为
/// `meshline-internet` 的转换是可能失败的）。
pub fn node_id(keystore: &Keystore) -> Result<NodeId, NodeError> {
    let key = transport_keypair(keystore)?;
    meshline_internet::identity::node_id_of_keypair(&key).map_err(|error| NodeError::Malformed {
        what: match error {
            meshline_internet::identity::IdentityError::NotEd25519 { .. } => {
                "the transport identity is not ed25519"
            }
            meshline_internet::identity::IdentityError::InvalidPublicKey => {
                "the transport identity key is not a valid ed25519 public key"
            }
        },
    })
}

/// 由密钥文件里的传输种子派生 libp2p 身份。同一份密钥文件永远得到同一个节点标识。
///
/// 这个种子就是节点的唯一身份种子：发现层（`meshline-discovery` 的 `Key::from_seed`）要复用
/// **同一份**种子，绝不另起一个身份或第二条 swarm（见 CREW 与线程报告里的装配顺序）。
///
/// # Errors
///
/// 种子不是合法的 ed25519 私钥时返回错误。
pub fn transport_keypair(keystore: &Keystore) -> Result<Keypair, NodeError> {
    let mut bytes = *keystore.node_seed();
    let secret =
        libp2p::identity::ed25519::SecretKey::try_from_bytes(&mut bytes).map_err(|_| {
            NodeError::Malformed {
                what: "the stored transport seed is not an ed25519 secret key",
            }
        })?;
    Ok(Keypair::from(libp2p::identity::ed25519::Keypair::from(
        secret,
    )))
}

/// 按配置组装 [`InternetConfig`]。
///
/// # Errors
///
/// 声明了尚未接线的本地链路、地址不是合法 multiaddr、或中继角色缺少公网地址时返回错误。
pub fn internet_config(config: &NodeConfig) -> Result<InternetConfig, NodeError> {
    for channel in &config.transport.enabled {
        if *channel != ChannelName::Internet {
            return Err(NodeError::unsupported(
                match channel {
                    ChannelName::Bluetooth => "the Bluetooth channel",
                    ChannelName::WifiDirect => "the Wi-Fi Direct channel",
                    _ => "the LoRa channel",
                },
                "the OS bindings for bluetooth / wifidirect / lora are not built yet",
            ));
        }
    }
    let listen = listen_addresses(config)?;
    let relay = relay_mode(config)?;
    let (direct_timeout, failures, probe) = config.nat_timing()?;
    let policy = DialPolicy::ADR_0004
        .with_direct_timeout(direct_timeout)
        .with_hole_punch_failures(failures)
        .with_direct_probe_interval(probe);
    Ok(InternetConfig {
        listen,
        relay,
        policy,
        max_frame: max_frame(),
        dht: DhtConfig::default(),
    })
}

/// 单帧上限必须装得下一个密封信封：消息层的正文会被封装成定长桶，最大一档是 4 MiB，节点还要
/// 在它外面加一个用途头。取默认的 64 KiB 会让一个合法的 20 KiB 正文在加密、上链之后才被传输层拒绝。
#[must_use]
pub fn max_frame() -> usize {
    let largest = meshline_crypto::seal::bucket::BUCKETS
        .last()
        .copied()
        .unwrap_or(meshline_internet::DEFAULT_MAX_FRAME);
    largest + FRAME_HEADROOM
}

/// 用途头（1 字节）与长度前缀之外的余量，留给将来在信封外面加字段。
const FRAME_HEADROOM: usize = 1024;

fn listen_addresses(config: &NodeConfig) -> Result<Vec<Multiaddr>, NodeError> {
    if !config.network.public_addresses.is_empty() {
        return config
            .network
            .public_addresses
            .iter()
            .map(|text| {
                text.parse::<Multiaddr>().map_err(|_| NodeError::Malformed {
                    what: "network.public_addresses contains an invalid multiaddr",
                })
            })
            .collect();
    }
    let internet = &config.transport.internet;
    let mut listen = Vec::new();
    if internet.tcp.enabled {
        listen.push(wildcard(&format!(
            "/ip4/0.0.0.0/tcp/{}",
            internet.tcp.port
        ))?);
    }
    if internet.quic.enabled {
        listen.push(wildcard(&format!(
            "/ip4/0.0.0.0/udp/{}/quic-v1",
            internet.quic.port
        ))?);
    }
    if listen.is_empty() {
        return Err(NodeError::unsupported(
            "an internet channel with neither TCP nor QUIC",
            "enable [transport.internet].tcp or .quic",
        ));
    }
    Ok(listen)
}

fn wildcard(text: &str) -> Result<Multiaddr, NodeError> {
    text.parse::<Multiaddr>().map_err(|_| NodeError::Malformed {
        what: "a listen address could not be built",
    })
}

fn relay_mode(config: &NodeConfig) -> Result<RelayMode, NodeError> {
    let serves = config.roles().contains(&Role::Relay) && config.relay.enabled;
    if !serves {
        // 客户端、存储节点与 bootstrap 节点都不接受预留：中继是配置出来的，不是默认行为。
        return Ok(RelayMode::Disabled);
    }
    let address =
        config.network.public_addresses.first().ok_or_else(|| {
            NodeError::unsupported("a relay without a public address", "ADR-0013 §3")
        })?;
    let public_address = address
        .parse::<Multiaddr>()
        .map_err(|_| NodeError::Malformed {
            what: "the relay's public address is not a multiaddr",
        })?;
    Ok(RelayMode::Server { public_address })
}

/// 把一条联系人记录里的端点登记给通道，让 `send` 知道怎么连上它。
///
/// # Errors
///
/// 端点不是合法 multiaddr，或通道拒绝该地址时返回错误。
pub async fn register_peer(
    channel: &impl meshline_transport::Channel,
    contact: &Contact,
) -> Result<(), NodeError> {
    let address = contact
        .addr
        .parse::<Multiaddr>()
        .map_err(|_| NodeError::Contact {
            reason: format!("contact {} has an invalid endpoint", contact.name()),
        })?;
    channel
        .register(&PeerAddr::resolved(contact.node, endpoint_of(&address)))
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
