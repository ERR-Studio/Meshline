// SPDX-License-Identifier: GPL-3.0-or-later
//! libp2p 行为组合与拨号栈（规格「2. 网络层」）。
//!
//! 一条互联网通道由这几个行为拼成，全部来自 well-known 的 rust-libp2p crate：
//!
//! - `identify`：交换监听地址与协议版本，供上层在地址变化后重新拨号。
//! - `ping`：连接保活与 RTT 观测；配合 [`crate::config::IDLE_CONNECTION_TIMEOUT`] 让直连不被
//!   误回收。
//! - `stream`：`/meshline/frame/1.0.0` 定长帧协议，一次发送一条流。
//! - `kad`：Kademlia（`/ipfs/kad/1.0.0`），ADR-0012 的 DHT。与帧协议共用同一条 swarm 与同一个
//!   ed25519 身份，所以发现的键空间与打洞直连的端点就是同一个节点，不需要第二套身份。
//! - `dcutr`：打洞直连（ADR-0004 的直连手段）。
//! - `relay_client` / `relay_server`：circuit relay v2。客户端在配置的中继上预留，服务端只在
//!   角色配置显式启用时接受预留。
//!
//! 传输栈固定为 QUIC **与** TCP(+Noise+yamux) 并行可用：`C-NET-1` 只规定直连先于中继，
//! ADR-0004 规定两种直连传输并行拨号。

use libp2p::identity::Keypair;
use libp2p::kad::store::MemoryStore;
use libp2p::swarm::Swarm;
use libp2p::{SwarmBuilder, dcutr, identify, kad, noise, ping, relay, tcp, yamux};
use libp2p_stream::{Behaviour as StreamBehaviour, Control};

use crate::config::{IDLE_CONNECTION_TIMEOUT, InternetConfig, RelayMode};
use crate::dht::{DhtConfig, DhtMode};
use crate::error::InternetError;

/// 本 crate 使用的帧协议名。
pub const FRAME_PROTOCOL: &str = "/meshline/frame/1.0.0";

/// 协议族版本，identify 用它与对端核对。
pub const PROTOCOL_VERSION: &str = "/meshline/1.0.0";

/// Kademlia 线协议名（ADR-0012：与 IPFS 生态一致，互操作成熟）。
pub const KAD_PROTOCOL: &str = "/ipfs/kad/1.0.0";

/// 所有行为拼成的复合行为。
#[derive(libp2p::swarm::NetworkBehaviour)]
pub(crate) struct Behaviour {
    pub(crate) identify: identify::Behaviour,
    pub(crate) ping: ping::Behaviour,
    pub(crate) stream: StreamBehaviour,
    pub(crate) dcutr: dcutr::Behaviour,
    pub(crate) relay_server: relay::Behaviour,
    pub(crate) relay_client: relay::client::Behaviour,
    pub(crate) kad: kad::Behaviour<MemoryStore>,
}

/// 建好的一条 swarm 与它的流控句柄。
pub(crate) struct Built {
    pub(crate) swarm: Swarm<Behaviour>,
    pub(crate) control: Control,
}

/// 按配置搭出 swarm。
///
/// # Errors
///
/// 传输栈搭建失败、监听地址非法时返回错误。
pub(crate) fn build(key: Keypair, config: &InternetConfig) -> Result<Built, InternetError> {
    let local = key.public().to_peer_id();
    let relay_enabled = matches!(config.relay, RelayMode::Server { .. });
    let swarm = SwarmBuilder::with_existing_identity(key.clone())
        .with_tokio()
        .with_tcp(
            tcp::Config::default(),
            noise::Config::new,
            yamux::Config::default,
        )
        .map_err(InternetError::transport)?;
    let swarm = swarm
        .with_quic()
        .with_relay_client(noise::Config::new, yamux::Config::default)
        .map_err(InternetError::transport)?;
    let mut swarm = swarm
        .with_behaviour(|key, relay_client| {
            let mut relay_server = relay::Behaviour::new(local, relay::Config::default());
            // 角色开关：未启用时显式关闭，避免任何外部地址让服务端「自动」变成中继（`C-ROLE-3`）。
            relay_server.set_status(Some(if relay_enabled {
                relay::Status::Enable
            } else {
                relay::Status::Disable
            }));
            Behaviour {
                kad: kademlia(local, &config.dht),
                identify: identify::Behaviour::new(identify::Config::new(
                    PROTOCOL_VERSION.into(),
                    key.public(),
                )),
                ping: ping::Behaviour::new(ping::Config::new()),
                stream: StreamBehaviour::new(),
                dcutr: dcutr::Behaviour::new(local),
                relay_server,
                relay_client,
            }
        })
        .map_err(InternetError::behaviour)?
        .with_swarm_config(|config| config.with_idle_connection_timeout(IDLE_CONNECTION_TIMEOUT))
        .build();

    for addr in &config.listen {
        swarm
            .listen_on(addr.clone())
            .map_err(InternetError::transport)?;
    }
    match &config.relay {
        RelayMode::Disabled => {}
        RelayMode::Client { reserves_on } => {
            for relay_address in reserves_on {
                let reservation: libp2p::Multiaddr = format!("{relay_address}/p2p-circuit")
                    .parse()
                    .map_err(InternetError::transport)?;
                swarm
                    .listen_on(reservation)
                    .map_err(InternetError::transport)?;
            }
        }
        RelayMode::Server { public_address } => {
            swarm.add_external_address(public_address.clone());
        }
    }

    let control = swarm.behaviour_mut().stream.new_control();
    Ok(Built { swarm, control })
}

/// 按 ADR-0012 的参数建出 Kademlia 行为。
fn kademlia(local: libp2p::PeerId, config: &DhtConfig) -> kad::Behaviour<MemoryStore> {
    let store = MemoryStore::with_config(
        local,
        kad::store::MemoryStoreConfig {
            max_records: config.max_records,
            max_value_bytes: config.max_value_bytes,
            ..kad::store::MemoryStoreConfig::default()
        },
    );
    let mut kad_config = kad::Config::new(libp2p::StreamProtocol::new(KAD_PROTOCOL));
    kad_config
        .set_kbucket_size(config.k())
        .set_parallelism(config.alpha())
        .set_query_timeout(config.query_timeout)
        .set_replication_interval(Some(config.replication_interval))
        // 入站记录先交给发现层的准入判断（验签 + 配额）再落盘：Kademlia 服务端会收到任何对端投来
        // 的记录，不过一道门就等于把本地记录池的容量交给陌生人。
        .set_record_filtering(kad::StoreInserts::FilterBoth);
    let mut behaviour = kad::Behaviour::with_config(local, store, kad_config);
    // `None` 是 libp2p 的 Auto：确认外部地址之后才转为服务端（`C-ROLE-3`：默认角色是客户端）。
    behaviour.set_mode(match config.mode {
        DhtMode::Auto => None,
        DhtMode::Client => Some(kad::Mode::Client),
        DhtMode::Server => Some(kad::Mode::Server),
    });
    behaviour
}
