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
}
