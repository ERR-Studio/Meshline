//! 存储面的对端方向：接住对端推来的分片请求，把回执交回给等它的人。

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
