// SPDX-License-Identifier: GPL-3.0-or-later
//! 跨帧搬运：一片装不进一帧时分段走，拼回来必须逐字节一致；段号缺了、重了、总数不对都要被拒。
//!
//! 链路是进程内的真端点（`common::wire`），单帧上限只有这样小的时候才会逼出分段搬运：默认档
//! 10+4 的一份 64 MiB 密文切成 6.4 MiB 一片，一帧只装得下 4 MiB。

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::identity::{Auth, Directory};
use common::wire::{Endpoint, Wire};
use meshline_core::{DeviceId, NodeId};
use meshline_storage::{
    Ciphertext, ContentBlobIds, ErasurePolicy, FixedPeers, InMemoryShardStore, NodeCapacity,
    QuotaConfig, ReedSolomon, RemoteShardStore, RequestPolicy, RoutedStore, ShardService,
    StorageService,
};
use meshline_transport::{Capability, Channel, ChannelError, ChannelKind, Inbound, Receipt};

/// 一条测试的硬预算：64 MiB 要过编码、切段、落位与重建。
const BUDGET: Duration = Duration::from_secs(120);

/// 一帧最多 4 MiB：比一片（6.4 MiB）小，分段是绕不过去的。
const MTU: usize = 4 << 20;

fn generous() -> QuotaConfig {
    QuotaConfig {
        max_bytes_per_peer: 64 << 20,
        max_shards_per_peer: 1024,
    }
}

fn quick() -> RequestPolicy {
    RequestPolicy {
        timeout: Duration::from_secs(5),
        attempts: 3,
    }
}

/// 一条把每帧大小记下来的通道：用来证明「真的分了几帧走」。
struct Watched {
    inner: Arc<Endpoint>,
    seen: Arc<Mutex<Vec<usize>>>,
}

#[async_trait]
impl Channel for Watched {
    fn kind(&self) -> ChannelKind {
        self.inner.kind()
    }

    fn capability(&self) -> Capability {
        self.inner.capability()
    }

    fn max_payload(&self) -> usize {
        self.inner.max_payload()
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        if let Ok(mut seen) = self.seen.lock() {
            seen.push(payload.len());
        }
        self.inner.send(peer, payload).await
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        self.inner.recv().await
    }
}

/// 一台只收分片的节点：端点、收件端与服务循环。
fn receiver(wire: &Arc<Wire>, directory: &Arc<Directory>, index: u8) -> NodeId {
    let node = common::node(index);
    let device = DeviceId::from_bytes([index; DeviceId::LEN]);
    directory.add(node, device, index);
    let endpoint = wire.attach(node);
    let service = Arc::new(ShardService::new(
        Arc::new(InMemoryShardStore::new()),
        Auth::new(node, device, index, Arc::clone(directory)),
        generous(),
        true,
    ));
    common::cluster::serve(endpoint, service);
    node
}

#[tokio::test]
async fn a_64_mib_object_crosses_a_frame_limited_channel_and_reassembles_exactly() {
    tokio::time::timeout(BUDGET, async {
        let wire = Wire::new(MTU);
        let directory = Arc::new(Directory::default());
        let writer = common::node(0);
        let device = DeviceId::from_bytes([0x10; DeviceId::LEN]);
        directory.add(writer, device, 0x10);
        let writer_auth = Auth::new(writer, device, 0x10, Arc::clone(&directory));

        let mut nodes = vec![writer];
        for index in 1..=4 {
            nodes.push(receiver(&wire, &directory, index));
        }

        let endpoint = wire.attach(writer);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let watched: Arc<dyn Channel> = Arc::new(Watched {
            inner: Arc::clone(&endpoint),
            seen: Arc::clone(&seen),
        });
        let client = RemoteShardStore::new(writer, watched, writer_auth, quick());
        let pump = Arc::clone(&client);
        tokio::spawn(async move {
            while let Ok(inbound) = endpoint.recv().await {
                pump.accept_reply(&inbound.from, &inbound.payload);
            }
        });

        let routed = RoutedStore::new(writer, Arc::new(InMemoryShardStore::new()), client);
        let capacities = nodes
            .iter()
            .map(|node| NodeCapacity::unlimited(*node))
            .collect::<Vec<_>>();
        let service = StorageService::with_peers(
            Arc::new(ReedSolomon::new()),
            Arc::new(routed),
            Arc::new(ContentBlobIds::new()),
            Arc::new(FixedPeers::new(capacities)),
            7,
        );

        let sealed = common::payload(64 << 20);
        let policy = ErasurePolicy::new(10, 4).expect("policy");
        let manifest = service
            .store_ciphertext(&Ciphertext::from_sealed_bytes(sealed.clone()), policy)
            .await
            .expect("a 64 MiB object is stored across the mesh");
        assert_eq!(manifest.ciphertext_len, sealed.len() as u64);
        assert!(
            manifest
                .stripes
                .iter()
                .flat_map(|stripe| &stripe.slots)
                .any(|slot| slot.node != writer),
            "some shards really went over the wire"
        );

        let back = service
            .retrieve_ciphertext(&manifest.blob)
            .await
            .expect("the object comes back")
            .expect("it is there");
        assert_eq!(back.as_bytes(), &sealed[..], "reassembled byte for byte");

        let sizes = seen.lock().expect("witness").clone();
        let shard_bytes = manifest.stripes[0].shard_bytes as usize;
        assert!(shard_bytes > MTU, "the fixture really needs chunking");
        assert!(
            sizes.iter().all(|size| *size <= MTU),
            "no frame exceeded the link's limit"
        );
        assert!(
            sizes.len() > manifest.policy.total_shards() as usize,
            "more frames than shards crossed the link: {} frames for {} shards",
            sizes.len(),
            manifest.policy.total_shards()
        );
    })
    .await
    .expect("bounded");
}
