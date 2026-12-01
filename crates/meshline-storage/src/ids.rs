// SPDX-License-Identifier: GPL-3.0-or-later
//! 对象寻址标识的来源。

use std::sync::atomic::{AtomicU64, Ordering};

use meshline_core::BlobId;

use crate::ciphertext::Ciphertext;

/// 为一份密文分配寻址标识。
///
/// 内容寻址（对密文做评审过的哈希）属于密码学原语，规格 §9#5 定案后由 `meshline-crypto` 提供
/// 实现。这里只留接缝：存储层不发明标识规则，也不把标识算法写死在写入路径里。
pub trait BlobIdSource: Send + Sync {
    /// 为一份已经封好的内容分配标识。
    fn mint(&self, ciphertext: &Ciphertext) -> BlobId;
}

/// 单调计数器标识源：只看序列号，不看内容。
///
/// 测试与本地装配用。它不做内容去重——同一份密文写两次会得到两个标识与两份分片；真实实现接入
/// 后这两件事才一致。
#[derive(Debug, Default)]
pub struct CountingBlobIds {
    next: AtomicU64,
}

impl CountingBlobIds {
    /// 从 0 开始计数。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 已经发出的标识数量。
    #[must_use]
    pub fn issued(&self) -> u64 {
        self.next.load(Ordering::Relaxed)
    }
}

impl BlobIdSource for CountingBlobIds {
    fn mint(&self, _ciphertext: &Ciphertext) -> BlobId {
        let sequence = self.next.fetch_add(1, Ordering::Relaxed);
        let mut bytes = [0_u8; BlobId::LEN];
        bytes[..8].copy_from_slice(&sequence.to_le_bytes());
        BlobId::from_bytes(bytes)
    }
}

/// 内容寻址标识源：标识是密文的 BLAKE3 摘要，带域分隔。
///
/// 两台节点对同一份密文算出同一个标识，所以它在整个集群里唯一，而不是在每个进程里从 0 数起。
/// 密文本身由发送端封装；标识只是它的摘要，不泄漏明文，也不泄漏内容之外的东西。
#[derive(Debug, Default)]
pub struct ContentBlobIds;

impl ContentBlobIds {
    /// 新建一个内容寻址标识源。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl BlobIdSource for ContentBlobIds {
    fn mint(&self, ciphertext: &Ciphertext) -> BlobId {
        let mut hasher = blake3::Hasher::new_derive_key("meshline.blob.id.v1");
        hasher.update(ciphertext.as_bytes());
        BlobId::from_bytes(*hasher.finalize().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting_ids_are_distinct_and_monotone() {
        let ids = CountingBlobIds::new();
        let empty = Ciphertext::from_sealed_bytes(Vec::new());
        let first = ids.mint(&empty);
        let second = ids.mint(&empty);
        assert_ne!(first, second);
        assert_eq!(ids.issued(), 2);
        assert_eq!(first.as_bytes()[0], 0);
        assert_eq!(second.as_bytes()[0], 1);
    }

    #[test]
    fn content_ids_are_the_same_on_every_node_and_differ_by_content() {
        let ids = ContentBlobIds::new();
        let first = Ciphertext::from_sealed_bytes(vec![1, 2, 3]);
        let same = Ciphertext::from_sealed_bytes(vec![1, 2, 3]);
        let other = Ciphertext::from_sealed_bytes(vec![1, 2, 4]);
        assert_eq!(ids.mint(&first), ids.mint(&same));
        assert_ne!(ids.mint(&first), ids.mint(&other));
        assert_ne!(
            ids.mint(&first),
            CountingBlobIds::new().mint(&first),
            "content addressing is not a counter"
        );
    }
}
