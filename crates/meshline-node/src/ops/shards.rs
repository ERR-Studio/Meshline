// SPDX-License-Identifier: GPL-3.0-or-later
//! 分片的存放与取回：跨节点真实搬运的两个入口。
//!
//! 附件走的是消息服务的 `BlobPort`（同步接缝，经搬运线程落地）；这两个入口给调用方与端到端测试
//! 一个直接、async 的路径，能明确指定冗余参数，也能看到清单里每个分片落在哪个节点。

use meshline_core::BlobId;
use meshline_storage::{Ciphertext, ErasurePolicy, ObjectManifest};

use crate::error::NodeError;
use crate::node::Node;

impl Node {
    /// 把一份已经封好的密文按分布计划存到本端与对端。
    ///
    /// # Errors
    ///
    /// 分布凑不出可重建的落点、某个对端不可达或拒绝时返回错误；此时本端不留下清单。
    pub async fn store_ciphertext(
        &self,
        sealed: &[u8],
        policy: ErasurePolicy,
    ) -> Result<ObjectManifest, NodeError> {
        self.storage
            .store_ciphertext(sealed, policy)
            .await
            .map_err(NodeError::Storage)
    }

    /// 按清单取回密文；本端账本里没有这个对象时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 分片搬运或重建失败时返回错误；音频文件等大对象同样走这条路径。
    pub async fn load_ciphertext(&self, blob: &BlobId) -> Result<Option<Ciphertext>, NodeError> {
        self.storage
            .read_ciphertext(blob)
            .await
            .map_err(NodeError::Storage)
    }
}
