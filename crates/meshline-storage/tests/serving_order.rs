//! 一轮慢写不许拖住分拣循环。
//!
//! 这里不测墙钟：先让一次存放**确实卡在仓库里**（仓库通过一条通道报告「我已经卡住了」），再看
//! 分拣循环有没有继续往下走。断言的是**事件顺序**——循环继续在前、回执在后——所以快机器与慢
//! 机器上结论一样。
//!
//! 顺带钉住并发额度：额度满了就不再排队，而是把这一条丢掉（而不是把它连同几十兆正文一起堆在
//! 堆上）。

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::identity::{Auth, Directory};
use meshline_core::{BlobId, DeviceId, NodeId};
use meshline_storage::{
    InMemoryShardStore, PeerAuth, QuotaConfig, ReplySink, SHARD_SERVING_WORKERS, ShardDigest,
    ShardFrame, ShardKey, ShardProof, ShardServer, ShardService, ShardStore, StorageError,
    remote::frame::{self, NONCE_LEN},
};
use tokio::sync::{Semaphore, mpsc};

/// 一条测试的硬预算。
const BUDGET: Duration = Duration::from_secs(20);

fn peer() -> NodeId {
    NodeId::from_bytes([0xa1; NodeId::LEN])
}

fn key(index: u16) -> ShardKey {
    ShardKey::new(BlobId::from_bytes([0x44; BlobId::LEN]), 0, 0, index)
}

/// 一个「写会停住，直到被放行」的仓库。
struct LatchStore {
    entered: mpsc::UnboundedSender<()>,
    release: Arc<Semaphore>,
    inner: InMemoryShardStore,
}

#[async_trait]
impl ShardStore for LatchStore {
    async fn put(&self, node: &NodeId, key: &ShardKey, bytes: &[u8]) -> Result<(), StorageError> {
        let _ = self.entered.send(());
        let _permit = self.release.acquire().await;
        self.inner.put(node, key, bytes).await
    }

    async fn get(
        &self,
        node: &NodeId,
        key: &ShardKey,
        expected: ShardDigest,
        shard_bytes: usize,
    ) -> Result<Option<Vec<u8>>, StorageError> {
        self.inner.get(node, key, expected, shard_bytes).await
    }
}

/// 记录回执到达顺序的出口。
struct Sink {
    log: Arc<Mutex<Vec<&'static str>>>,
    delivered: mpsc::UnboundedSender<()>,
}

#[async_trait]
impl ReplySink for Sink {
    async fn deliver(&self, _to: &NodeId, _reply: Vec<u8>) {
        if let Ok(mut log) = self.log.lock() {
            log.push("reply");
        }
        let _ = self.delivered.send(());
    }
}

fn request(index: u16) -> Vec<u8> {
    let directory = Arc::new(Directory::default());
    let device = DeviceId::from_bytes([0x1a; DeviceId::LEN]);
    directory.add(peer(), device, 0x11);
    let auth: Arc<dyn PeerAuth> = Auth::new(peer(), device, 0x11, directory);
    let body = common::payload(64);
    let digest = ShardDigest::of(&body);
    let nonce = [index as u8; NONCE_LEN];
    let proof: ShardProof = auth
        .prove(&frame::transcript(
            frame::KIND_PUT,
            &key(index),
            &nonce,
            &digest,
            &[],
        ))
        .expect("prove");
    ShardFrame::Put {
        key: key(index),
        nonce,
        digest,
        body,
        proof,
    }
    .encode()
    .expect("encode")
}

/// 一套服务池 + 卡住的仓库：服务池、两个事件口（进入写、发出回执）、放行闸、顺序日志。
struct Bench {
    server: Arc<ShardServer>,
    entered: mpsc::UnboundedReceiver<()>,
    delivered: mpsc::UnboundedReceiver<()>,
    release: Arc<Semaphore>,
    log: Arc<Mutex<Vec<&'static str>>>,
}

fn pool() -> Bench {
    let (entered, entered_rx) = mpsc::unbounded_channel();
    let (delivered, delivered_rx) = mpsc::unbounded_channel();
    let release = Arc::new(Semaphore::new(0));
    let log = Arc::new(Mutex::new(Vec::new()));
    let store = Arc::new(LatchStore {
        entered,
        release: Arc::clone(&release),
        inner: InMemoryShardStore::new(),
    });
    let directory = Arc::new(Directory::default());
    let device = DeviceId::from_bytes([0x1a; DeviceId::LEN]);
    directory.add(peer(), device, 0x11);
    let auth: Arc<dyn PeerAuth> = Auth::new(peer(), device, 0x11, directory);
    let service = Arc::new(ShardService::new(store, auth, QuotaConfig::DEFAULT, true));
    let sink = Arc::new(Sink {
        log: Arc::clone(&log),
        delivered,
    });
    Bench {
        server: ShardServer::new(service, sink),
        entered: entered_rx,
        delivered: delivered_rx,
        release,
        log,
    }
}

#[tokio::test]
async fn a_slow_shard_write_does_not_hold_up_the_dispatch_loop() {
    tokio::time::timeout(BUDGET, async {
        let Bench {
            server,
            mut entered,
            mut delivered,
            release,
            log,
        } = pool();

        assert!(
            server.dispatch(peer(), request(0)),
            "the dispatch loop took the request and moved on"
        );
        entered
            .recv()
            .await
            .expect("the write is now stuck in the store");
        assert!(
            log.lock().expect("log").is_empty(),
            "no reply yet: the write really is still in progress"
        );

        // 分拣循环在这里照常继续处理下一条：这就是「慢写不拖住投递」。
        log.lock().expect("log").push("loop_continued");
        release.add_permits(1);
        delivered
            .recv()
            .await
            .expect("the reply arrives after the write");

        assert_eq!(
            log.lock().expect("log").clone(),
            vec!["loop_continued", "reply"],
            "the loop moved on before the slow shard was answered"
        );
    })
    .await
    .expect("bounded");
}

#[tokio::test]
async fn the_pool_never_runs_more_writes_than_its_named_worker_count() {
    tokio::time::timeout(BUDGET, async {
        let Bench {
            server,
            mut entered,
            mut delivered,
            release,
            ..
        } = pool();

        for index in 0..SHARD_SERVING_WORKERS {
            assert!(server.dispatch(peer(), request(index as u16)));
            entered
                .recv()
                .await
                .expect("every worker is now inside the store");
        }
        assert!(
            !server.dispatch(peer(), request(99)),
            "a full pool sheds instead of queueing payloads it cannot start"
        );
        assert_eq!(server.shed(), 1);

        release.add_permits(SHARD_SERVING_WORKERS);
        for _ in 0..SHARD_SERVING_WORKERS {
            delivered.recv().await.expect("every held write finishes");
        }
        assert!(
            server.dispatch(peer(), request(7)),
            "a freed worker takes the next request"
        );
        entered.recv().await.expect("the last write starts");
        release.add_permits(1);
        delivered.recv().await.expect("and finishes");
    })
    .await
    .expect("bounded");
}
