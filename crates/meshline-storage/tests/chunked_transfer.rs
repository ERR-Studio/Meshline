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
    ChunkMeta, Ciphertext, ContentBlobIds, ErasurePolicy, FixedPeers, InMemoryShardStore,
    MAX_SHARD_BYTES, NodeCapacity, PeerAuth, QuotaConfig, ReedSolomon, Refusal, RemoteShardStore,
    RequestPolicy, RoutedStore, ShardDigest, ShardFrame, ShardKey, ShardProof, ShardService,
    StorageService, remote::frame,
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

/// 一条收件端，用来直接丢入站帧。
fn service() -> (
    Arc<ShardService>,
    Arc<InMemoryShardStore>,
    Arc<dyn PeerAuth>,
) {
    let directory = Arc::new(Directory::default());
    let peer = NodeId::from_bytes([0xa1; NodeId::LEN]);
    let device = DeviceId::from_bytes([0x1a; DeviceId::LEN]);
    directory.add(peer, device, 0x11);
    let auth: Arc<dyn PeerAuth> = Auth::new(peer, device, 0x11, directory);
    let store = Arc::new(InMemoryShardStore::new());
    let service = Arc::new(ShardService::new(
        Arc::clone(&store) as Arc<dyn meshline_storage::ShardStore>,
        Arc::clone(&auth),
        generous(),
        true,
    ));
    (service, store, auth)
}

fn peer() -> NodeId {
    NodeId::from_bytes([0xa1; NodeId::LEN])
}

fn key() -> ShardKey {
    ShardKey::new(
        meshline_core::BlobId::from_bytes([0x3d; meshline_core::BlobId::LEN]),
        0,
        0,
        0,
    )
}

fn chunk(
    auth: &Arc<dyn PeerAuth>,
    meta: ChunkMeta,
    body: &[u8],
    nonce: u8,
    whole: ShardDigest,
) -> Vec<u8> {
    let digest = whole;
    let nonce = [nonce; frame::NONCE_LEN];
    let signed = frame::transcript(
        frame::KIND_PUT_CHUNK,
        &key(),
        &nonce,
        &digest,
        &meta.to_bytes(),
    );
    let proof: ShardProof = auth.prove(&signed).expect("prove");
    ShardFrame::PutChunk {
        key: key(),
        nonce,
        digest,
        meta,
        body: body.to_vec(),
        proof,
    }
    .encode()
    .expect("encode")
}

fn commit(auth: &Arc<dyn PeerAuth>, meta: ChunkMeta, digest: ShardDigest) -> Vec<u8> {
    let nonce = [0xf0; frame::NONCE_LEN];
    let signed = frame::transcript(
        frame::KIND_COMMIT,
        &key(),
        &nonce,
        &digest,
        &meta.to_bytes(),
    );
    let proof: ShardProof = auth.prove(&signed).expect("prove");
    ShardFrame::Commit {
        key: key(),
        nonce,
        digest,
        meta,
        proof,
    }
    .encode()
    .expect("encode")
}

fn refusal(reply: &[u8]) -> Refusal {
    match ShardFrame::decode(reply).expect("a decodable reply") {
        ShardFrame::Refused { refusal, .. } => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

async fn ask(service: &ShardService, request: &[u8]) -> Vec<u8> {
    service
        .handle(&peer(), request)
        .await
        .expect("the service answers a request")
}

#[tokio::test]
async fn a_conflicting_duplicate_chunk_is_refused_and_the_partial_is_dropped() {
    tokio::time::timeout(BUDGET, async {
        let (service, store, auth) = service();
        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);
        let meta = ChunkMeta::new(0, 2, whole.len() as u32);

        let accepted = ask(&service, &chunk(&auth, meta, &whole[..48], 1, digest)).await;
        assert!(matches!(
            ShardFrame::decode(&accepted).expect("decode"),
            ShardFrame::Stored { durable: false, .. }
        ));

        // 同一个段号、不同的字节：协议违规，整份作废。
        let refused = ask(
            &service,
            &chunk(&auth, meta, b"different bytes entirely", 2, digest),
        )
        .await;
        assert_eq!(refusal(&refused), Refusal::Malformed);

        // 作废之后提交也拿不到东西。
        let refused = ask(&service, &commit(&auth, meta, digest)).await;
        assert_eq!(refusal(&refused), Refusal::Malformed);
        assert_eq!(store.len().expect("len"), 0, "nothing was stored");
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_commit_with_a_missing_chunk_is_refused() {
    tokio::time::timeout(BUDGET, async {
        let (service, store, auth) = service();
        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);
        let meta = ChunkMeta::new(0, 2, whole.len() as u32);

        ask(&service, &chunk(&auth, meta, &whole[..48], 1, digest)).await;
        let refused = ask(&service, &commit(&auth, meta, digest)).await;
        assert_eq!(
            refusal(&refused),
            Refusal::Malformed,
            "one chunk is missing"
        );
        assert_eq!(store.len().expect("len"), 0);
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn a_chunk_stream_that_disagrees_with_its_declared_size_is_refused() {
    tokio::time::timeout(BUDGET, async {
        let (service, store, auth) = service();
        let whole = common::payload(96);
        let digest = ShardDigest::of(&whole);

        // 声明 200 字节，实际只送来 96：提交时对不上。
        let meta = ChunkMeta::new(0, 2, 200);
        let a = ask(&service, &chunk(&auth, meta, &whole[..48], 1, digest)).await;
        let b = ask(
            &service,
            &chunk(&auth, ChunkMeta::new(1, 2, 200), &whole[48..], 2, digest),
        )
        .await;
        assert!(matches!(
            ShardFrame::decode(&a).expect("decode"),
            ShardFrame::Stored { .. }
        ));
        assert!(matches!(
            ShardFrame::decode(&b).expect("decode"),
            ShardFrame::Stored { .. }
        ));
        let refused = ask(&service, &commit(&auth, meta, digest)).await;
        assert_eq!(refusal(&refused), Refusal::Malformed);
        assert_eq!(store.len().expect("len"), 0);

        // 声明得比送来的还小：第二段自己就超了。
        let tiny = ChunkMeta::new(1, 2, 60);
        assert!(matches!(
            ShardFrame::decode(
                &ask(
                    &service,
                    &chunk(&auth, ChunkMeta::new(0, 2, 60), &whole[..48], 3, digest)
                )
                .await
            )
            .expect("decode"),
            ShardFrame::Stored { .. }
        ));
        let refused = ask(&service, &chunk(&auth, tiny, &whole[48..], 4, digest)).await;
        assert_eq!(refusal(&refused), Refusal::Malformed);
        assert_eq!(store.len().expect("len"), 0);
        assert!(MAX_SHARD_BYTES > whole.len());
    })
    .await
    .expect("bounded");
}
