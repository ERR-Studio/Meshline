// SPDX-License-Identifier: GPL-3.0-or-later
//! 由分片重建一条条带的密文字节。
//!
//! 从 [`crate::reed_solomon`] 里分出来的理由很单纯：编码是"切+算校验"、解码是"凑够 k 片解方程"，
//! 两者的失败模式与测试方式都不同，放在一个文件里只会互相淹没。

use reed_solomon_simd::ReedSolomonDecoder;

use crate::{ErasurePolicy, StorageError, codec::StripeShape, shard::Shard};

/// 用一条条带的任意不少于 k 个分片还原它的密文字节（含填充）。
pub(crate) fn stripe_bytes(
    policy: ErasurePolicy,
    shape: StripeShape,
    shards: &[Shard],
) -> Result<Vec<u8>, StorageError> {
    let data = usize::from(policy.data_shards());
    let parity = usize::from(policy.parity_shards());
    let shard_bytes = shape.shard_bytes;
    if shard_bytes == 0 {
        return Err(StorageError::Decode {
            reason: "stripe shape has a zero shard size",
        });
    }

    let mut originals: Vec<Option<&[u8]>> = vec![None; data];
    let mut recoveries: Vec<Option<&[u8]>> = vec![None; parity];
    for shard in shards {
        if shard.bytes.len() != shard_bytes {
            return Err(StorageError::Decode {
                reason: "shard size does not match the stripe shape",
            });
        }
        match usize::from(shard.index) {
            index if index < data => originals[index] = Some(&shard.bytes),
            index if index < data + parity => recoveries[index - data] = Some(&shard.bytes),
            _ => {
                return Err(StorageError::Decode {
                    reason: "shard index is outside the policy",
                });
            }
        }
    }

    let given = originals.iter().flatten().count() + recoveries.iter().flatten().count();
    if given < data {
        return Err(StorageError::ThresholdNotMet {
            have: u16::try_from(given).map_err(|_| StorageError::Decode {
                reason: "shard count does not fit in a 16-bit index",
            })?,
            need: policy.data_shards(),
        });
    }

    let mut decoder = ReedSolomonDecoder::new(data, parity, shard_bytes)
        .map_err(|_| crate::reed_solomon::unsupported_code())?;
    for (index, slot) in originals.iter().enumerate() {
        if let Some(bytes) = slot {
            decoder
                .add_original_shard(index, bytes)
                .map_err(|_| StorageError::Decode {
                    reason: "the decoder rejected an original shard",
                })?;
        }
    }
    for (index, slot) in recoveries.iter().enumerate() {
        if let Some(bytes) = slot {
            decoder
                .add_recovery_shard(index, bytes)
                .map_err(|_| StorageError::Decode {
                    reason: "the decoder rejected a parity shard",
                })?;
        }
    }

    let decoded = decoder.decode().map_err(|_| StorageError::Decode {
        reason: "the decoder could not restore the missing shards",
    })?;
    let mut out = vec![0_u8; shard_bytes * data];
    for index in 0..data {
        let source = match originals[index] {
            Some(bytes) => bytes,
            None => decoded
                .restored_original(index)
                .ok_or(StorageError::Decode {
                    reason: "the decoder left a missing shard unrestored",
                })?,
        };
        out[index * shard_bytes..(index + 1) * shard_bytes].copy_from_slice(source);
    }
    drop(decoded);
    Ok(out)
}
