//! 存储面的对端方向：接住对端推来的分片请求，把回执交回给等它的人。
//!
//! **服务循环在这里是串行的**：一个分片请求会占住分拣循环，直到本端仓库给出答案。内存仓库的
//! 答案是即时的，所以现在没有问题；等分片落到盘上，一次慢写就会连带拖住消息投递。那时第一件要
//! 做的事是把分片请求挪出服务循环（自己的任务 + 有界并发），而不是把服务循环调快。

use meshline_core::NodeId;
use meshline_storage::Counts;

use super::StoragePlane;

impl StoragePlane {
    /// 处理一条入站分片请求；要回就回，不该回就不回。
    pub async fn serve(&self, from: NodeId, payload: &[u8]) -> Option<Vec<u8>> {
        match &self.endpoint {
            Some(endpoint) => endpoint.handle(&from, payload).await,
            None => None,
        }
    }

    /// 把一条入站回执交给等它的那次请求。
    pub fn accept_reply(&self, from: NodeId, payload: &[u8]) {
        if let Some(remote) = &self.remote {
            remote.accept_reply(&from, payload);
        }
    }

    /// 远端搬运的计数。
    #[must_use]
    pub fn counts(&self) -> Option<Counts> {
        self.remote.as_ref().map(|remote| remote.counts())
    }
}
