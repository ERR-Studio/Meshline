//! 写入路径与两个密码学接缝（规格「4. 存储层」）。
//!
//! 规格把顺序写死：完整文件先在本地加密，再对密文分片并做纠删编码，最后分布到多个节点；不得
//! 先分片再在各节点上加密，也不得把明文完整副本交给任何存储节点。[`write`] 就是这条顺序的
//! 唯一入口，因此任何实现都无法把明文喂给编码器。
//!
//! 加密原语与纠删编码算法本身尚未实现，见规格 §9 第 5 项与第 4 项。

use meshline_core::NodeId;
use meshline_incentive::{ContributionEvent, ContributionKind, ContributionSink, IncentiveError};

use crate::{ErasurePolicy, StorageError};

/// 本地加密后的内容。
pub struct Sealed {
    /// 密文字节。这是唯一允许离开发送端的东西。
    pub ciphertext: Vec<u8>,
}

/// 一个待分布的分片。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shard {
    /// 分片在编码集合中的序号。
    pub index: u16,
    /// 分片字节，已属于密文。
    pub bytes: Vec<u8>,
}

/// 一次写入产出的全部分片。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Distribution {
    /// 本次写入使用的编码参数。
    pub policy: ErasurePolicy,
    /// 编码得到的全部分片。
    pub shards: Vec<Shard>,
}

impl Distribution {
    /// 全部分片的总字节数，用于上报贡献。
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.shards.iter().map(|shard| shard.bytes.len()).sum()
    }
}

/// 本地加密接缝。实现必须只返回密文，并且不把密钥或明文写进任何日志。
pub trait ContentSealer: Send + Sync {
    /// 加密一份明文。
    ///
    /// # Errors
    ///
    /// 缺少内容密钥时返回错误；不得以明文作为回退返回。
    fn seal(&self, plaintext: &[u8]) -> Result<Sealed, StorageError>;
}

/// 分片与纠删编码接缝。
pub trait ShardEncoder: Send + Sync {
    /// 把密文切成 [`ErasurePolicy`] 规定的分片数。
    ///
    /// # Errors
    ///
    /// 密文为空或参数不可用时返回错误。
    fn encode(&self, ciphertext: &[u8], policy: ErasurePolicy) -> Result<Vec<Shard>, StorageError>;
}

/// 按规格规定的顺序执行一次写入。
///
/// # Errors
///
/// 加密或编码失败时返回错误，且不会产出部分分片。
pub fn write(
    sealer: &dyn ContentSealer,
    encoder: &dyn ShardEncoder,
    policy: ErasurePolicy,
    plaintext: &[u8],
) -> Result<Distribution, StorageError> {
    let sealed = sealer.seal(plaintext)?;
    let shards = encoder.encode(&sealed.ciphertext, policy)?;
    Ok(Distribution { policy, shards })
}

/// 把本地保留的分片作为存储贡献上报（规格 §8）。
///
/// 只上报用量，不参与计价；费率与核验见规格 §9 第 1 项与第 6 项。
///
/// # Errors
///
/// 链客户端不可达或拒绝该事件时返回错误。
pub fn report_local_shards(
    sink: &dyn ContributionSink,
    node: NodeId,
    distribution: &Distribution,
) -> Result<(), IncentiveError> {
    let units = u64::try_from(distribution.byte_len()).map_err(|_| IncentiveError::Rejected {
        reason: "stored byte count does not fit in u64",
    })?;
    sink.report(ContributionEvent::new(
        ContributionKind::Storage,
        node,
        units,
    ))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Default, Clone)]
    struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn record(&self, entry: impl Into<String>) {
            self.0.lock().expect("log").push(entry.into());
        }

        fn entries(&self) -> Vec<String> {
            self.0.lock().expect("log").clone()
        }
    }

    struct Sealer {
        log: Log,
    }

    impl ContentSealer for Sealer {
        fn seal(&self, plaintext: &[u8]) -> Result<Sealed, StorageError> {
            self.log.record(format!("seal {}", plaintext.len()));
            Ok(Sealed {
                ciphertext: plaintext.iter().map(|byte| byte ^ 0xff).collect(),
            })
        }
    }

    struct Encoder {
        log: Log,
    }

    impl ShardEncoder for Encoder {
        fn encode(
            &self,
            ciphertext: &[u8],
            policy: ErasurePolicy,
        ) -> Result<Vec<Shard>, StorageError> {
            self.log.record(format!(
                "encode {} {}",
                ciphertext.len(),
                policy.total_shards()
            ));
            assert_eq!(ciphertext, &[0xa5_u8; 4]);
            Ok((0..policy.total_shards())
                .map(|index| Shard {
                    index,
                    bytes: vec![index as u8],
                })
                .collect())
        }
    }

    #[test]
    fn seals_before_encoding_and_encoder_only_sees_ciphertext() {
        let log = Log::default();
        let sealer = Sealer { log: log.clone() };
        let encoder = Encoder { log: log.clone() };
        let policy = ErasurePolicy::new(2, 1).expect("policy");

        let distribution = write(&sealer, &encoder, policy, &[0x5a; 4]).expect("write");

        assert_eq!(log.entries(), vec!["seal 4", "encode 4 3"]);
        assert_eq!(distribution.shards.len(), 3);
        assert_eq!(distribution.byte_len(), 3);
    }

    #[test]
    fn a_failed_seal_never_reaches_the_encoder() {
        struct Refusing(Log);

        impl ContentSealer for Refusing {
            fn seal(&self, _plaintext: &[u8]) -> Result<Sealed, StorageError> {
                self.0.record("seal");
                Err(StorageError::Encrypt {
                    reason: "no content key",
                })
            }
        }

        let log = Log::default();
        let encoder = Encoder { log: log.clone() };
        let policy = ErasurePolicy::new(2, 1).expect("policy");
        let error = write(&Refusing(log.clone()), &encoder, policy, b"plain").err();

        assert!(matches!(error, Some(StorageError::Encrypt { .. })));
        assert_eq!(log.entries(), vec!["seal"]);
    }
}
