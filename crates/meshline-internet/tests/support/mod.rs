// SPDX-License-Identifier: GPL-3.0-or-later
//! 进程内 swarm 测试的公共装配。
//!
//! 每个测试都在同一台机器上用 127.0.0.1 起真实的 libp2p 节点：真实的 QUIC/TCP、真实的 Noise
//! 握手、真实的 circuit relay。没有 mock，也没有 sleep 之外的等待——所有等待都带预算。
//!
//! 每个测试只用到其中一部分辅助函数，因此本模块允许出现「这个二进制里没人用」的项。
#![allow(dead_code)]

use std::net::TcpListener;
use std::time::Duration;

use libp2p::Multiaddr;
use meshline_core::NodeId;
use meshline_internet::{InternetChannel, InternetConfig, RelayMode, endpoint_of};
use meshline_transport::{Channel, PeerAddr};

/// 单次等待的硬预算：CI 里每个测试都要在几秒内结束。
pub const BUDGET: Duration = Duration::from_secs(10);

/// 一个本地端口，先占住再释放，用来让监听地址与对外声明地址一致。
pub fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral port");
    listener.local_addr().expect("local addr").port()
}

/// 本机监听地址：`/ip4/127.0.0.1/tcp/<port>`。
pub fn loopback(port: u16) -> Multiaddr {
    format!("/ip4/127.0.0.1/tcp/{port}")
        .parse()
        .expect("valid loopback multiaddr")
}

/// 启动一个只拨号的节点。
pub async fn outgoing() -> InternetChannel {
    InternetChannel::start(InternetConfig::outgoing_only())
        .await
        .expect("outgoing channel starts")
}

/// 启动一个只拨号的节点，使用给定的时序参数。
pub async fn outgoing_with(policy: meshline_internet::DialPolicy) -> InternetChannel {
    let config = InternetConfig::outgoing_only().with_policy(policy);
    InternetChannel::start(config)
        .await
        .expect("outgoing channel starts")
}

/// 启动一个在随机端口监听的节点，返回通道与它的监听地址。
pub async fn listening(name: &str) -> (InternetChannel, Multiaddr) {
    let port = free_port();
    let address = loopback(port);
    let config = InternetConfig::listening(vec![address.clone()]);
    let channel = InternetChannel::start(config)
        .await
        .unwrap_or_else(|error| panic!("{name} starts: {error}"));
    (channel, address)
}

/// 启动一个承担中继角色的节点，返回通道、监听地址与它对外声明的地址。
pub async fn relay_server() -> (InternetChannel, Multiaddr) {
    let port = free_port();
    let address = loopback(port);
    let config = InternetConfig::listening(vec![address.clone()]).with_relay(RelayMode::Server {
        public_address: address.clone(),
    });
    let channel = InternetChannel::start(config)
        .await
        .expect("relay server starts");
    (channel, address)
}

/// 让 `dialer` 记住 `target` 的一个端点地址。
pub async fn learn(dialer: &InternetChannel, target: NodeId, address: Multiaddr) {
    dialer
        .register(&PeerAddr::resolved(target, endpoint_of(&address)))
        .await
        .expect("endpoint is accepted");
}

/// 带预算地收一条报文。
pub async fn recv(channel: &InternetChannel) -> Vec<u8> {
    tokio::time::timeout(BUDGET, channel.recv())
        .await
        .expect("inbound frame inside the budget")
        .expect("inbound frame")
        .payload
}

/// 节点标识。
pub fn node(channel: &InternetChannel) -> NodeId {
    channel
        .local_node()
        .expect("started channel has an identity")
}

/// 一段不是合法 UTF-8、且含帧头字节的载荷，用来证明通道不看内容。
pub fn opaque_payload() -> Vec<u8> {
    let mut payload = vec![0xff, 0xfe, 0x00, 0x00, 0x00, 0x08, 0x80, 0x81];
    payload.extend((0..600u32).map(|index| (index % 256) as u8));
    payload
}
