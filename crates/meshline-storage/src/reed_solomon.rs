//! GF(256) Reed-Solomon 的具体实现（`reed-solomon-simd`，许可证 MIT AND BSD-3-Clause）。
//!
//! 这个模块只做字节进出：分片落在哪个节点、怎么搬运，都在别处决定。

use reed_solomon_simd::{ReedSolomonDecoder, ReedSolomonEncoder};

use crate::{
    ErasurePolicy, StorageError,
    ciphertext::Ciphertext,
    codec::{EncodedObject, ErasureCoder, ObjectShape},
    shard::Shard,
};

/// 基于 GF(256) 的 Reed-Solomon 实现。
#[derive(Debug, Default, Clone, Copy)]
pub struct ReedSolomon;

impl ErasureCoder for ReedSolomon {
    fn encode(
        &self,
        ciphertext: &Ciphertext,
        policy: ErasurePolicy,
    ) -> Result<EncodedObject, StorageError> {
        let data = usize::from(policy.data_shards());
        let parity = usize::from(policy.parity_shards());
        let plain = ciphertext.as_bytes();
        // 编码库要求分片长度非零且是 2 的倍数（SIMD 对齐），否则拒绝整个参数组合。
        let shard_bytes = plain.len().div_ceil(data).max(1).next_multiple_of(2);

        let mut padded = vec![0_u8; shard_bytes * data];
        padded[..plain.len()].copy_from_slice(plain);

        let mut encoder =
            ReedSolomonEncoder::new(data, parity, shard_bytes).map_err(|_| unsupported_code())?;
        for chunk in padded.chunks_exact(shard_bytes) {
            encoder
                .add_original_shard(chunk)
                .map_err(|_| unsupported_code())?;
        }
        let encoded = encoder.encode().map_err(|_| StorageError::Encode {
            reason: "the encoder rejected the shard set",
        })?;

        let mut shards: Vec<Shard> = padded
            .chunks_exact(shard_bytes)
            .enumerate()
            .map(|(index, chunk)| Shard::new(index as u16, chunk.to_vec()))
            .collect();
        for offset in 0..parity {
            let recovery = encoded.recovery(offset).ok_or(StorageError::Encode {
                reason: "the encoder returned fewer parity shards than requested",
            })?;
            shards.push(Shard::new((data + offset) as u16, recovery.to_vec()));
        }

        Ok(EncodedObject {
            policy,
            ciphertext_len: plain.len(),
            shard_bytes,
            shards,
        })
    }

    fn reconstruct(
        &self,
        policy: ErasurePolicy,
        shape: ObjectShape,
        shards: &[Shard],
    ) -> Result<Ciphertext, StorageError> {
        let shard_bytes = shape.shard_bytes;
        let ciphertext_len = shape.ciphertext_len;
        let data = usize::from(policy.data_shards());
        let parity = usize::from(policy.parity_shards());
        if shard_bytes == 0 {
            return Err(StorageError::Decode {
                reason: "object shape has a zero shard size",
            });
        }

        let mut originals: Vec<Option<&[u8]>> = vec![None; data];
        let mut recoveries: Vec<Option<&[u8]>> = vec![None; parity];
        for shard in shards {
            if shard.bytes.len() != shard_bytes {
                return Err(StorageError::Decode {
                    reason: "shard size does not match the object shape",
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

        let mut decoder =
            ReedSolomonDecoder::new(data, parity, shard_bytes).map_err(|_| unsupported_code())?;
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

        if ciphertext_len > out.len() {
            return Err(StorageError::Decode {
                reason: "reconstructed data is shorter than the recorded ciphertext length",
            });
        }
        out.truncate(ciphertext_len);
        Ok(Ciphertext::from_sealed_bytes(out))
    }
}

fn unsupported_code() -> StorageError {
    StorageError::Encode {
        reason: "the code parameters are not supported by the erasure coder",
    }
}
