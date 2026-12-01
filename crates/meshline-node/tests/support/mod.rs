// SPDX-License-Identifier: GPL-3.0-or-later
//! 端到端测试的装配：两个真实节点、各自独立的配置与密钥文件、一个进程内集群存储面。
//!
//! 这里没有任何假网络：两个节点各起一条真的 libp2p swarm，在 127.0.0.1 上用真的 TCP 与 Noise
//! 握手互连。唯一的替身是存储面——两个节点共享一个 `StorageService`，用来在一个进程里扮演
//! 「一个集群」。跨节点取回清单的网络路径还不存在（见线程报告），这一点在测试里写明。

#![allow(dead_code)]

#[allow(unused_imports)]
pub use own::Own;
pub mod genesis;
mod own;
mod workspace;

use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;

use meshline_node::config::RoleName;
use meshline_node::keystore::Keystore;
use meshline_node::storage::StoragePlane;
use meshline_node::{Node, Role};
use meshline_storage::{NodeCapacity, StorageService};

// 重导出给需要自己拼配置的测试用；只起一个节点的测试用不到它，所以按二进制分别可能未使用。
#[allow(unused_imports)]
pub use workspace::{Workspace, toml_path};

/// 单次等待的硬预算。CI 里每个测试都要在这之内结束。
pub const BUDGET: Duration = Duration::from_secs(20);

/// 一对已经互加联系人的节点。
pub struct Pair {
    /// 目录，drop 时删除。
    pub workspace: Workspace,
    /// 节点 A。
    pub a: Arc<Node>,
    /// 节点 B。
    pub b: Arc<Node>,
    /// 在测试进程内串行化「起 swarm」这件事，见 [`swarm_slot`]。
    _slot: tokio::sync::OwnedMutexGuard<()>,
}

/// 一次只让一对节点（两条 swarm）在同一个测试进程里跑。
///
/// 端到端测试各自要起两条真实 swarm；同一进程里四五个测试并行时，CI 的小机器会把直连拨号挤到
/// 超时，于是失败的是调度而不是被测行为。串行化之后每个测试都是亚秒级，总时长几乎不变。
pub fn swarm_slot() -> &'static Arc<tokio::sync::Mutex<()>> {
    static SLOT: OnceLock<Arc<tokio::sync::Mutex<()>>> = OnceLock::new();
    SLOT.get_or_init(|| Arc::new(tokio::sync::Mutex::new(())))
}

impl Pair {
    /// 起两个客户端角色的节点，并在它们之间交换联系人。
    pub async fn start() -> Self {
        Self::start_with(&[RoleName::Client], &[RoleName::Client]).await
    }

    /// 按给定角色起两个节点，并交换联系人。
    pub async fn start_with(a_roles: &[RoleName], b_roles: &[RoleName]) -> Self {
        let slot = Arc::clone(swarm_slot()).lock_owned().await;
        let workspace = Workspace::new();
        let (a, b) = pair_in(&workspace, a_roles, b_roles).await;
        exchange(&a, &b).await;
        Self {
            workspace,
            a,
            b,
            _slot: slot,
        }
    }
}

/// 起一个节点。它自己的存储面只有自己一个候选节点，所以附件写入会明确失败——这是节点在
/// 没有存储对端时的真实状态，不是降级。
pub async fn start_one(
    workspace: &Workspace,
    name: &str,
    roles: &[RoleName],
    relay: bool,
    storage: bool,
) -> Arc<Node> {
    let config = workspace.config(name, roles, relay, storage);
    let _ = workspace.keystore(name);
    Node::start_with_vault(&config, workspace.vault(name), None)
        .await
        .expect("the node starts")
}

/// 起两个节点，共用一个进程内集群存储面（两个节点都是它的候选节点）。
pub async fn pair_in(
    workspace: &Workspace,
    a_roles: &[RoleName],
    b_roles: &[RoleName],
) -> (Arc<Node>, Arc<Node>) {
    let config_a = workspace.config("a", a_roles, false, false);
    let config_b = workspace.config("b", b_roles, false, false);
    let ids: Vec<meshline_core::NodeId> = ["a", "b"]
        .iter()
        .map(|name| {
            let key_path = workspace.keystore(name);
            let keystore = Keystore::open(&workspace.vault(name), &key_path)
                .expect("the keystore we just wrote opens");
            meshline_node::transport::node_id(&keystore).expect("transport identity")
        })
        .collect();
    // 一个集群至少要有 ceil((k+m)/m) 个放了分片的节点（ADR-0005：10+4 要 4 个）。这里只起两个
    // 真实节点，所以存储面再登记一个确定性的第三个成员，用来承载内存分片仓库里的那一份。
    let witness = meshline_core::NodeId::from_bytes([0x5a; meshline_core::NodeId::LEN]);
    let nodes = ids
        .iter()
        .copied()
        .chain(std::iter::once(witness))
        .map(NodeCapacity::unlimited)
        .collect::<Vec<_>>();
    let service = StorageService::in_memory(nodes, 7);
    let plane = Arc::new(StoragePlane::new(Arc::new(service), None).expect("the storage worker"));
    let a = Node::start_with_vault(&config_a, workspace.vault("a"), Some(Arc::clone(&plane)))
        .await
        .expect("node a starts");
    let b = Node::start_with_vault(&config_b, workspace.vault("b"), Some(plane))
        .await
        .expect("node b starts");
    (a, b)
}

/// 双向交换联系人。
pub async fn exchange(a: &Node, b: &Node) {
    let card_b = b.contact_card().await.expect("b's contact card");
    let card_a = a.contact_card().await.expect("a's contact card");
    a.add_contact(&card_b).await.expect("a learns b");
    b.add_contact(&card_a).await.expect("b learns a");
}

/// 让 A 与 B 建立一对一会话。
///
/// CI 机器小时，同一台机器上并行的 swarm 会互相抢 CPU；一次直连超时不是被测行为，所以这里重试
/// 有限次（每次尝试都走同一条真实路径，真故障仍然会失败）。
pub async fn session(a: &Node, b: &Node) {
    let mut last = None;
    for _ in 0..3 {
        match a.open_direct(b.identity()).await {
            Ok(()) => return,
            Err(error) => last = Some(error),
        }
    }
    panic!("direct session: {:?}", last.expect("at least one attempt"));
}

/// 反复检查直到出现结果或预算耗尽。
pub async fn eventually<F, Fut, T>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + BUDGET;
    loop {
        if let Some(value) = check().await {
            return value;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// 一段字节里是否出现了某段明文。
#[must_use]
pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

/// 一组字节里是否出现了某段明文。
#[must_use]
pub fn any_contains<'a>(chunks: impl IntoIterator<Item = &'a Vec<u8>>, needle: &[u8]) -> bool {
    chunks.into_iter().any(|chunk| contains(chunk, needle))
}

/// 角色集合的文本，便于断言。
#[must_use]
pub fn roles(node: &Node) -> Vec<Role> {
    node.config().roles()
}
