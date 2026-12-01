// SPDX-License-Identifier: GPL-3.0-or-later
//! GF(2^16) Reed-Solomon 的具体实现（`reed-solomon-simd`，许可证 MIT AND BSD-3-Clause）。
//!
//! 这个模块只做字节进出：分片落在哪个节点、怎么搬运，都在别处决定；条带怎么切，由
//! [`crate::stripe`] 按 ADR-0005 的公式给出。
//!
//! 编码库工作在 **GF(2^16)** 上，一组的分片上限是 65536 个元素，分片长度必须非零且是 2 的倍数。

use reed_solomon_simd::ReedSolomonEncoder;

use crate::{
    ErasurePolicy, StorageError,
    ciphertext::Ciphertext,
    codec::{EncodedObject, ErasureCoder, Stripe, StripeShape},
    shard::Shard,
    stripe::{self, MAX_SHARD_BYTES},
};

/// 基于 GF(2^16) 的 Reed-Solomon 实现。
#[derive(Debug, Clone, Copy)]
pub struct ReedSolomon {
    shard_limit: usize,
}

impl Default for ReedSolomon {
    fn default() -> Self {
        Self::new()
    }
}

impl ReedSolomon {
    /// 用 ADR-0005 的单片上限（16 MiB）构造。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            shard_limit: MAX_SHARD_BYTES,
        }
    }

    /// 换一个单片上限。
    ///
    /// 只为测试与容量演练存在：生产路径一律走 ADR-0005 的 16 MiB，改变它就是把条带切得比 ADR
    /// 说的小。切分逻辑本身按传入的上限工作，不假设具体数值。
    #[must_use]
    pub const fn with_shard_limit(shard_bytes: usize) -> Self {
        Self {
            shard_limit: shard_bytes,
        }
    }

    fn build_stripe(
        index: u16,
        chunk: &[u8],
        policy: ErasurePolicy,
        shard_bytes: usize,
    ) -> Result<Stripe, StorageError> {
        let data = usize::from(policy.data_shards());
        let parity = usize::from(policy.parity_shards());

        if chunk.len() > shard_bytes * data {
            return Err(StorageError::Encode {
                reason: "stripe bytes exceed the stripe shape",
            });
        }
        let mut padded = vec![0_u8; shard_bytes * data];
        padded[..chunk.len()].copy_from_slice(chunk);

        let mut encoder =
            ReedSolomonEncoder::new(data, parity, shard_bytes).map_err(|_| unsupported_code())?;
        for piece in padded.chunks_exact(shard_bytes) {
            encoder
                .add_original_shard(piece)
                .map_err(|_| unsupported_code())?;
        }
        let encoded = encoder.encode().map_err(|_| StorageError::Encode {
            reason: "the encoder rejected the shard set",
        })?;

        let mut shards: Vec<Shard> = padded
            .chunks_exact(shard_bytes)
            .enumerate()
            .map(|(slot, piece)| Shard::new(slot as u16, piece.to_vec()))
            .collect();
        for offset in 0..parity {
            let recovery = encoded.recovery(offset).ok_or(StorageError::Encode {
                reason: "the encoder returned fewer parity shards than requested",
            })?;
            shards.push(Shard::new((data + offset) as u16, recovery.to_vec()));
        }

        Ok(Stripe {
            index,
            shard_bytes,
            shards,
        })
    }
}

impl ErasureCoder for ReedSolomon {
    fn encode(
        &self,
        ciphertext: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<EncodedObject, StorageError> {
        let plan = stripe::plan_with_limit(ciphertext.len() as u64, policy, self.shard_limit)?;
        let capacity = plan.capacity(policy);
        let bytes = ciphertext.as_bytes();

        let mut stripes = Vec::new();
        if bytes.is_empty() {
            stripes.push(Self::build_stripe(0, &[], policy, plan.shard_size)?);
        } else {
            for (index, chunk) in bytes.chunks(capacity).enumerate() {
                let index = u16::try_from(index).map_err(|_| StorageError::Encode {
                    reason: "stripe index does not fit in 16 bits",
                })?;
                stripes.push(Self::build_stripe(index, chunk, policy, plan.shard_size)?);
            }
        }

        Ok(EncodedObject {
            policy,
            ciphertext_len: bytes.len(),
            stripes,
        })
    }

    fn encode_stripe(
        &self,
        shape: StripeShape,
        bytes: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<Stripe, StorageError> {
        Self::build_stripe(shape.index, bytes.as_bytes(), policy, shape.shard_bytes)
    }

    fn reconstruct(
        &self,
        policy: ErasurePolicy,
        shape: StripeShape,
        shards: &[Shard],
    ) -> Result<Vec<u8>, StorageError> {
        crate::rs_decode::stripe_bytes(policy, shape, shards)
    }
}

pub(crate) fn unsupported_code() -> StorageError {
    StorageError::Encode {
        reason: "the code parameters are not supported by the erasure coder",
    }
}
