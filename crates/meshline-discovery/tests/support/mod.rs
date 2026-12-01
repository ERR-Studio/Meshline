// SPDX-License-Identifier: GPL-3.0-or-later
//! 进程内多节点装配：真实 swarm、真实 Kademlia，只在 127.0.0.1 上跑。
//!
//! 这里没有 mock 发现：每个节点都是一条真的 libp2p 通道加一套真的 `/ipfs/kad/1.0.0` 行为。
//! 唯一被"造"出来的是 bootstrap **列表**本身（签名键、条目、版本号），那是数据，不是发现算法。

// 每个测试二进制只用到其中一部分辅助函数，因此"这个二进制里没人用"的项是正常的。
#![allow(dead_code, unused_imports)]

mod list;
mod payloads;

pub use list::{distinct_operators, entries, genesis_chain, peers};
pub use payloads::sample_payloads;

use std::net::TcpListener;
use std::time::Duration;

use meshline_core::NodeId;
use meshline_discovery::bootstrap::{BootstrapEntry, Chain, GenesisKeyring, Publication};
use meshline_discovery::key::DayBucket;
use meshline_discovery::{Discovery, Key, LookupPolicy};
use meshline_internet::{DhtConfig, DhtMode, InternetConfig};

/// 一次入网阶段的预算。测试自己还有更外层的总超时。
pub const JOIN_BUDGET: Duration = Duration::from_secs(3);

/// 每个测试的总超时：任何一步卡住都要在它之内失败，而不是挂住 CI。
pub const TEST_TIMEOUT: Duration = Duration::from_secs(30);

/// 创世密钥环的钥匙数目（ADR-0012）。
pub const KEYRING_SIZE: usize = 7;

/// 一个测试节点。
pub struct Node {
    pub discovery: Discovery,
    pub addresses: Vec<String>,
}

impl Node {
    /// 本端标识。
    pub fn node_id(&self) -> NodeId {
        self.discovery.local()
    }

    /// 本端 32 字节标识，用来写 bootstrap 条目。
    pub fn id_bytes(&self) -> [u8; 32] {
        *self.node_id().as_bytes()
    }
}

/// 一套创世密钥与其公钥环。
pub struct Keys {
    pub keys: Vec<Key>,
    pub ring: GenesisKeyring,
}

impl Keys {
    /// 造七把测试钥匙。
    pub fn new() -> Self {
        let keys: Vec<Key> = (0..KEYRING_SIZE)
            .map(|_| Key::generate().expect("randomness"))
            .collect();
        let ring = GenesisKeyring::new(keys.iter().map(Key::public).collect()).expect("seven keys");
        Self { keys, ring }
    }

    /// 用前 `count` 把钥匙签名。
    pub fn signers(&self, count: usize) -> Vec<&Key> {
        self.keys.iter().take(count).collect()
    }
}

/// 一个本地空闲端口。先占住再释放，让监听地址与对外声明的地址一致。
pub fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind an ephemeral port");
    listener.local_addr().expect("local addr").port()
}

/// 一个由种子确定的、合法的 32 字节节点标识（ed25519 公钥的字节形态）。
///
/// bootstrap 条目里的 `peer_id` 必须恰好是公钥字节：发现层会把它当公钥解析出 libp2p 身份，
/// 用来核对地址里的 `/p2p/`，所以测试不能随便填 32 个字节。
pub fn identity(seed: u8) -> [u8; 32] {
    Key::from_seed(&[seed; 32]).public()
}

/// 某个 32 字节标识对应的 libp2p 地址串片段。
pub fn peer_of(node: &[u8; 32]) -> String {
    let key = libp2p::identity::ed25519::PublicKey::try_from_bytes(node)
        .expect("a 32-byte ed25519 public key");
    libp2p::PeerId::from_public_key(&libp2p::identity::PublicKey::from(key)).to_string()
}

/// 一条**身份对得上、端口没人听**的地址串：模拟「这条 bootstrap 条目已经下线」。
///
/// 身份必须与条目里写的 `peer_id` 一致，否则它连拨号阶段都进不去（见 `dial_for`），
/// 那样测的就不是「节点死了」，而是「条目写错了」。
pub fn dead_address_for(node: &[u8; 32]) -> String {
    format!("/ip4/127.0.0.1/tcp/{}/p2p/{}", free_port(), peer_of(node))
}

/// 一个随机的、肯定没人监听的地址。
pub fn dead_address() -> String {
    let key = libp2p::identity::Keypair::generate_ed25519();
    format!(
        "/ip4/127.0.0.1/tcp/{}/p2p/{}",
        free_port(),
        key.public().to_peer_id()
    )
}

/// 起一个监听在 127.0.0.1 上的发现节点。
pub async fn node(chain: Chain) -> Node {
    let port = free_port();
    let address = format!("/ip4/127.0.0.1/tcp/{port}");
    let listen = address.parse().expect("valid loopback multiaddr");
    let policy = LookupPolicy::proxied(JOIN_BUDGET);
    let config = InternetConfig::listening(vec![listen]).with_dht(DhtConfig {
        mode: DhtMode::Server,
        query_timeout: JOIN_BUDGET,
        ..DhtConfig::default()
    });
    let discovery = Discovery::start(config, chain, policy)
        .await
        .expect("the discovery node starts");
    // 监听地址由驱动循环异步登记，等到它出现再返回：否则测试拿到的节点没有可拨地址。
    let deadline = tokio::time::Instant::now() + JOIN_BUDGET;
    while discovery.dialable_addresses().is_empty() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let addresses = discovery.dialable_addresses();
    assert!(!addresses.is_empty(), "a started node listens somewhere");
    Node {
        discovery,
        addresses,
    }
}

/// 一条以给定条目开局的签名链。条目不能为空：ADR 不允许没有条目的版本。
///
/// 创世版本由七把钥匙里的四把签名，正好是常规门槛。
pub fn chain_with(keys: &Keys, entries: Vec<BootstrapEntry>) -> Chain {
    let publication = Publication::new(1, [0u8; 32], entries, 1_700_000_000)
        .expect("a version with entries")
        .seal(&keys.signers(4))
        .expect("signed");
    Chain::genesis(publication, keys.ring.clone()).expect("a valid genesis list")
}

/// 一条列表里什么都给不出来的链。
///
/// ADR-0012 不允许真正"空"的版本，所以这里用一条已经超过 180 天没被重签的条目——它在使用时
/// 自动失效，等价于"列表已经没有任何活条目"。拿它当"不需要 bootstrap 数据的节点"的默认链。
pub fn chain_with_no_live_entries(keys: &Keys) -> Chain {
    let stale_id = identity(9);
    let stale = BootstrapEntry::new(
        stale_id,
        vec![dead_address_for(&stale_id)],
        1_700_000_000 - 200 * 86_400,
        keys.keys[0].public(),
    )
    .expect("valid entry");
    chain_with(keys, vec![stale])
}

/// 一条指向某个节点的条目。
pub fn entry_for(node: &Node, operator: [u8; 32], added_at: u64) -> BootstrapEntry {
    BootstrapEntry::new(node.id_bytes(), node.addresses.clone(), added_at, operator)
        .expect("valid entry")
}

/// 等节点连上至少一个对端。
pub async fn wait_joined(discovery: &Discovery) -> bool {
    let deadline = tokio::time::Instant::now() + JOIN_BUDGET;
    while tokio::time::Instant::now() < deadline {
        if discovery.connected() > 0 {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    false
}

/// 今天的天序号。
pub fn today() -> DayBucket {
    DayBucket::from_unix_seconds(now_seconds())
}

/// 当前 Unix 秒。
pub fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_secs()
}
