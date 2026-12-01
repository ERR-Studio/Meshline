// SPDX-License-Identifier: GPL-3.0-or-later
//! 服务接缝（规格 §3「消息服务与存储服务是并行关系」、§7、§8）。
//!
//! 消息微服务需要存放较大对象时只调用这里的 trait，不直接依赖 `meshline-storage`。
//! 真实实现由 `meshline-node` 在装配时注入，因此替换存储内部实现不会迫使消息服务重构，
//! 两个服务之间也不存在编译期依赖。

use alloc::vec::Vec;

use crate::{BlobId, Result};

/// 内容存放接缝：只搬运密文。
///
/// 规格 §4 的写入路径要求明文不离开发送端，所以实现方收到的字节已经是端侧加密后的密文，
/// 存储节点任何时候都不持有解密所需密钥。
pub trait ContentStore: Send + Sync {
    /// 存放一份密文，返回可用于取回的标识。
    ///
    /// # Errors
    ///
    /// 存放失败时返回错误；实现方不得以明文回退。
    fn put(&self, ciphertext: &[u8]) -> Result<BlobId>;

    /// 按标识取回密文。标识不存在时返回 `Ok(None)`。
    ///
    /// # Errors
    ///
    /// 读取或分片重建失败时返回错误。
    fn get(&self, id: &BlobId) -> Result<Option<Vec<u8>>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;

    struct Refusing;

    impl ContentStore for Refusing {
        fn put(&self, _ciphertext: &[u8]) -> Result<BlobId> {
            Err(Error::NotImplemented {
                subsystem: "content store",
                pending: "spec §4 storage microservice",
            })
        }

        fn get(&self, _id: &BlobId) -> Result<Option<Vec<u8>>> {
            Err(Error::NotImplemented {
                subsystem: "content store",
                pending: "spec §4 storage microservice",
            })
        }
    }

    #[test]
    fn seam_is_object_safe() {
        let store: Box<dyn ContentStore> = Box::new(Refusing);
        let error = store.put(b"ciphertext").err();
        assert!(matches!(error, Some(Error::NotImplemented { .. })));
    }
}
