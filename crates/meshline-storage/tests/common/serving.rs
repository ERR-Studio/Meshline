// SPDX-License-Identifier: GPL-3.0-or-later
//! 「一个会停住的仓库 + 一个有界服务池」的测试装配。
//!
//! 仓库通过一条通道报告「我已经停在写里了」，测试因此可以**确认**慢写确实卡住之后，再看分拣
//! 循环有没有继续——断言的是事件顺序，不是墙钟。

#![allow(dead_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use meshline_core::{BlobId, DeviceId, NodeId};
use meshline_storage::{
    InMemoryShardStore, PeerAuth, QuotaConfig, ReplySink, ShardDigest, ShardFrame, ShardKey,
    ShardProof, ShardServer, ShardService, ShardStore, StorageError,
    remote::frame::{self, NONCE_LEN},
};
use tokio::sync::{Semaphore, mpsc};

use super::identity::{Auth, Directory};

/// 一套「一个会停住的仓库 + 一个有界服务池」的装配。
pub struct Bench {
    /// 服务池。
    pub server: Arc<ShardServer>,
    /// 每有一次写停进仓库，这里收到一个事件。
    pub entered: mpsc::UnboundedReceiver<()>,
    /// 每发出一条回执，这里收到一个事件。
    pub delivered: mpsc::UnboundedReceiver<()>,
    /// 放行闸：每加一个许可，放行一条停住的写。
    pub release: Arc<Semaphore>,
    /// 事件顺序。
    pub log: Arc<Mutex<Vec<&'static str>>>,
}

/// 第 `index` 个对端。
pub fn peer(index: u8) -> NodeId {
    NodeId::from_bytes([index.wrapping_add(1); NodeId::LEN])
}

/// 一个对端的设备：由对端标识本身推出来，签名与信任表因此不必互相对表。
fn device_of(peer: NodeId) -> DeviceId {
    DeviceId::from_bytes([peer.as_bytes()[0]; DeviceId::LEN])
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

/// 一条由 `from` 签名的存放请求。
pub fn request(from: NodeId, index: u16) -> Vec<u8> {
    let directory = Arc::new(Directory::default());
    let device = device_of(from);
    directory.add(from, device, 0x11);
    let auth: Arc<dyn PeerAuth> = Auth::new(from, device, 0x11, directory);
    let body = super::payload(64);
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

/// 装配一套池子：`peers` 个对端都被信任。
pub fn bench(peers: &[NodeId]) -> Bench {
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
    for peer in peers {
        directory.add(*peer, device_of(*peer), 0x11);
    }
    // 每一帧都由它自己的对端签名：身份关按送来的那个对端查设备表，所以本端自己的标识在这里
    // 不参与判定。
    let auth: Arc<dyn PeerAuth> = Auth::new(peers[0], device_of(peers[0]), 0x11, directory);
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

/// 一次等待的硬预算。
pub const WAIT: Duration = Duration::from_secs(5);
