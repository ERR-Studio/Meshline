// SPDX-License-Identifier: GPL-3.0-or-later
//! 有界分片服务池：把承接别人的分片挪出节点的分拣循环。
//!
//! 分片请求是要碰盘的：一次慢写如果跑在分拣循环里，排在它后面的消息投递就得一起等。这里给
//! 分片服务一份**自己的**并发额度（[`SHARD_SERVING_WORKERS`]），分拣循环只把请求交进来就
//! 继续走，回执由池里的任务发出去。
//!
//! 额度满了就**丢掉**这一条请求，而不是排队：排队的每一条都攥着一份最多几十兆的正文，队列本身
//! 就是一个吃内存的入口。丢掉是有代价的——发送端要等超时、重发同样的请求——但代价落在发送端
//! 的预算里，不在本端的堆上。重发是安全的：同一段、同一片重发都是幂等的。
//!
//! 顺序由协议本身保证，不由池保证：同一片的段带显式段号，收件端按键与段号拼装；回执带着原请求
//! 的随机数，所以谁先发回去都不影响对端对号入座。这里打乱的是「谁先被处理」，不是「哪一段算
//! 第几段」。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use meshline_core::NodeId;
use tokio::sync::Semaphore;

use super::server::ShardService;

/// 同时处理几条分片请求。
///
/// 四条的依据是「一个对端一片一片地发」：同一片的分段是串行的，而且服务端要按对端对齐配额账本
/// （同一对端的存放是串行的），所以这四条车道实际是留给四个对端的；四条够让几个对端同时进出，
/// 又不至于让慢盘把整台机器的工作线程占光。
pub const SHARD_SERVING_WORKERS: usize = 4;

/// 回执的去处：节点把一段分片回执装进自己的帧壳发出去。
#[async_trait]
pub trait ReplySink: Send + Sync {
    /// 把一条回执交给它对应的对端。
    async fn deliver(&self, to: &NodeId, reply: Vec<u8>);
}

/// 分片服务池。
pub struct ShardServer {
    service: Arc<ShardService>,
    sink: Arc<dyn ReplySink>,
    permits: Arc<Semaphore>,
    shed: AtomicU64,
}

impl ShardServer {
    /// 用收件端与回执去处装配。
    #[must_use]
    pub fn new(service: Arc<ShardService>, sink: Arc<dyn ReplySink>) -> Arc<Self> {
        Arc::new(Self {
            service,
            sink,
            permits: Arc::new(Semaphore::new(SHARD_SERVING_WORKERS)),
            shed: AtomicU64::new(0),
        })
    }

    /// 在分拣循环里调用：立刻返回，处理与回执都在池里。
    ///
    /// 返回 `false` 表示额度满了、这一条被丢掉（发送端会在自己的预算内重发）。
    pub fn dispatch(self: &Arc<Self>, from: NodeId, payload: Vec<u8>) -> bool {
        let Ok(permit) = Arc::clone(&self.permits).try_acquire_owned() else {
            self.shed.fetch_add(1, Ordering::Relaxed);
            return false;
        };
        let pool = Arc::clone(self);
        tokio::spawn(async move {
            let _permit = permit;
            if let Some(reply) = pool.service.handle(&from, &payload).await {
                pool.sink.deliver(&from, reply).await;
            }
        });
        true
    }

    /// 因为额度满了被丢掉的请求数。
    #[must_use]
    pub fn shed(&self) -> u64 {
        self.shed.load(Ordering::Relaxed)
    }

    /// 底层收件端。
    #[must_use]
    pub fn service(&self) -> &Arc<ShardService> {
        &self.service
    }
}
