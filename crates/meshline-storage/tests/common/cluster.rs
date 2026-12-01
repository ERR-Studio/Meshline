//! 一套「两个节点 + 一条链路」的装配：服务循环、客户端仓库与答非所问的对端。

#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use meshline_core::{DeviceId, NodeId};
use meshline_storage::{
    PeerAuth, QuotaConfig, RemoteShardStore, RequestPolicy, ShardFrame, ShardKey, ShardService,
};

use meshline_transport::Channel;

use super::identity::{Auth, Directory};
use super::wire::{Endpoint, Wire};

/// 一条端点的服务循环：收到请求就交给收件端，回执原样送回。
pub fn serve(endpoint: Arc<Endpoint>, service: Arc<ShardService>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Ok(inbound) = endpoint.recv().await {
            if let Some(reply) = service.handle(&inbound.from, &inbound.payload).await {
                let _ = endpoint.send(&inbound.from, &reply).await;
            }
        }
    })
}

/// 一个答非所问的对端：收到存放请求，却把回执签成另一个键。
pub fn serve_rogue(endpoint: Arc<Endpoint>, auth: Arc<Auth>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Ok(inbound) = endpoint.recv().await {
            let Ok(ShardFrame::Put {
                key, nonce, digest, ..
            }) = ShardFrame::decode(&inbound.payload)
            else {
                continue;
            };
            let wrong = ShardKey::new(
                key.blob,
                key.generation.wrapping_add(1),
                key.stripe,
                key.index,
            );
            let transcript = meshline_storage::remote::frame::transcript(
                meshline_storage::remote::frame::KIND_STORED,
                &wrong,
                &nonce,
                &digest,
            );
            let Ok(proof) = auth.prove(&transcript) else {
                continue;
            };
            let reply = ShardFrame::Stored {
                key: wrong,
                nonce,
                proof,
            };
            if let Ok(bytes) = reply.encode() {
                let _ = endpoint.send(&inbound.from, &bytes).await;
            }
        }
    })
}

/// 一套「两个节点 + 一条链路」的测试装配。
pub struct Cluster {
    /// 交换机。
    pub wire: Arc<Wire>,
    /// 端点 A。
    pub a: Arc<Endpoint>,
    /// 端点 B。
    pub b: Arc<Endpoint>,
    /// B 的收件端。
    pub service: Arc<ShardService>,
    /// A 的身份关。
    pub a_auth: Arc<Auth>,
    /// B 的服务循环句柄。
    pub serving: tokio::task::JoinHandle<()>,
}

/// 建一对端点，两端互相信任，B 的配额与单帧上限按参数给。
pub async fn cluster(quota: QuotaConfig, mtu: usize) -> Cluster {
    let wire = Wire::new(mtu);
    let a_node = NodeId::from_bytes([0xa1; NodeId::LEN]);
    let b_node = NodeId::from_bytes([0xb2; NodeId::LEN]);
    let directory = Arc::new(Directory::default());
    let a_device = DeviceId::from_bytes([0x1a; DeviceId::LEN]);
    let b_device = DeviceId::from_bytes([0x2b; DeviceId::LEN]);
    directory.add(a_node, a_device, 0x11);
    directory.add(b_node, b_device, 0x22);
    let a_auth = Auth::new(a_node, a_device, 0x11, Arc::clone(&directory));
    let b_auth = Auth::new(b_node, b_device, 0x22, Arc::clone(&directory));
    let a = wire.attach(a_node);
    let b = wire.attach(b_node);
    let store = Arc::new(meshline_storage::InMemoryShardStore::new());
    let service = Arc::new(ShardService::new(store, b_auth.clone(), quota));
    let serving = serve(Arc::clone(&b), Arc::clone(&service));
    Cluster {
        wire,
        a,
        b,
        service,
        a_auth,
        serving,
    }
}

/// 客户端一侧的仓库，外加一条把入站回执交给它的循环——节点里这件事由服务循环做。
pub fn client(
    endpoint: Arc<Endpoint>,
    auth: Arc<Auth>,
    policy: RequestPolicy,
) -> Arc<RemoteShardStore> {
    let store = RemoteShardStore::new(auth.node(), endpoint.clone(), auth, policy);
    let pumping = Arc::clone(&store);
    tokio::spawn(async move {
        while let Ok(inbound) = endpoint.recv().await {
            pumping.accept_reply(&inbound.from, &inbound.payload);
        }
    });
    store
}

/// 另一台对端（用同一张信任表再登记一次），用来验证名字空间按所有者分开。
pub fn second_peer(cluster: &Cluster) -> (Arc<Endpoint>, Arc<Auth>) {
    let node = NodeId::from_bytes([0xc3; NodeId::LEN]);
    let device = DeviceId::from_bytes([0x3c; DeviceId::LEN]);
    cluster.a_auth.directory().add(node, device, 0x33);
    let auth = Auth::new(node, device, 0x33, Arc::clone(cluster.a_auth.directory()));
    (cluster.wire.attach(node), auth)
}

/// 一个短超时的策略：测试要能在预算内跑完。
#[must_use]
pub fn quick_policy() -> RequestPolicy {
    RequestPolicy {
        timeout: Duration::from_millis(120),
        attempts: 3,
    }
}
