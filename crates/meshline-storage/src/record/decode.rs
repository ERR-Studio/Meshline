// SPDX-License-Identifier: GPL-3.0-or-later
//! 把盘上的字节读回一条账本记录。
//!
//! 每一次取用都先核对余量：任何截断、任何未知版本、任何超出余量的计数都被拒绝，绝不按对方写的
//! 数字去分配内存。

use meshline_core::{BlobId, NodeId};

use super::super::{
    ErasurePolicy, StorageError,
    ledger::ManagedObject,
    manifest::{ObjectManifest, ShardSlot, StripeLayout},
    shard::ShardDigest,
    supersede::SupersededManifest,
};
use super::encode::{MANIFEST_MIN, SLOT_LEN, SUPERSEDED_PREFIX, VERSION};
use crate::delete::SoftDelete;

const MAGIC: &[u8; 6] = b"MSHMAN";

/// 读回一条记录。
///
/// # Errors
///
/// 标签或版本不符、长度不足、计数超出余量、参数非法或多出字节时返回错误。
pub(crate) fn decode(bytes: &[u8]) -> Result<ManagedObject, StorageError> {
    let mut reader = Reader::new(bytes);
    if reader.take(MAGIC.len(), "a record shorter than its own header")? != MAGIC {
        return Err(bad("the file is not a manifest record"));
    }
    if reader.byte("a record carried no version")? != VERSION {
        return Err(bad("unknown manifest record version"));
    }
    let next_generation = reader.u32()?;
    let deleted_at = match reader.byte("a record carried no delete flag")? {
        0 => None,
        _ => Some(reader.u64()?),
    };
    let superseded_count = reader.count(
        MANIFEST_MIN + SUPERSEDED_PREFIX,
        "too many superseded manifests",
    )?;
    let mut superseded = Vec::with_capacity(superseded_count);
    for _ in 0..superseded_count {
        let superseded_at_ms = reader.u64()?;
        superseded.push(SupersededManifest {
            manifest: read_manifest(&mut reader)?,
            superseded_at_ms,
        });
    }
    let current = read_manifest(&mut reader)?;
    reader.done()?;
    let deleted = deleted_at.map(|at_ms| SoftDelete::new(current.blob, at_ms));
    Ok(ManagedObject {
        current,
        superseded,
        deleted,
        next_generation,
    })
}

fn read_manifest(reader: &mut Reader<'_>) -> Result<ObjectManifest, StorageError> {
    let blob = BlobId::from_bytes(reader.fixed::<{ BlobId::LEN }>()?);
    let generation = reader.u32()?;
    let policy = ErasurePolicy::new(reader.u16()?, reader.u16()?)
        .map_err(|_| bad("a stored manifest carries an invalid erasure policy"))?;
    let ciphertext_len = reader.u64()?;
    let stripe_count = reader.u16()?;
    let stripes_len = reader.count(MANIFEST_MIN, "too many stripes")?;
    let mut stripes = Vec::with_capacity(stripes_len.min(64));
    for _ in 0..stripes_len {
        let index = reader.u16()?;
        let shard_bytes = reader.u64()?;
        let slots_len = reader.count(SLOT_LEN, "too many shard slots")?;
        let mut slots = Vec::with_capacity(slots_len.min(64));
        for _ in 0..slots_len {
            let index = reader.u16()?;
            let node = NodeId::from_bytes(reader.fixed::<{ NodeId::LEN }>()?);
            let digest = ShardDigest::from_bytes(reader.fixed::<{ crate::shard::DIGEST_LEN }>()?);
            slots.push(ShardSlot {
                index,
                node,
                digest,
            });
        }
        stripes.push(StripeLayout {
            index,
            shard_bytes,
            slots,
        });
    }
    Ok(ObjectManifest {
        blob,
        generation,
        policy,
        ciphertext_len,
        stripe_count,
        stripes,
    })
}

fn bad(reason: &'static str) -> StorageError {
    StorageError::Disk { reason }
}

/// 按定宽逐段读；每次取用都先核对余量。
struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    fn take(&mut self, len: usize, reason: &'static str) -> Result<&'a [u8], StorageError> {
        if self.rest.len() < len {
            return Err(bad(reason));
        }
        let (head, rest) = self.rest.split_at(len);
        self.rest = rest;
        Ok(head)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], StorageError> {
        let bytes = self.take(N, "a record is truncated")?;
        let mut out = [0_u8; N];
        out.copy_from_slice(bytes);
        Ok(out)
    }

    fn byte(&mut self, reason: &'static str) -> Result<u8, StorageError> {
        Ok(self.take(1, reason)?[0])
    }

    fn u16(&mut self) -> Result<u16, StorageError> {
        Ok(u16::from_be_bytes(self.fixed::<2>()?))
    }

    fn u32(&mut self) -> Result<u32, StorageError> {
        Ok(u32::from_be_bytes(self.fixed::<4>()?))
    }

    fn u64(&mut self) -> Result<u64, StorageError> {
        Ok(u64::from_be_bytes(self.fixed::<8>()?))
    }

    /// 一个计数：必须装得下 `entry` 宽度的条目，否则余量本身就不够，不该按它分配。
    fn count(&mut self, entry: usize, reason: &'static str) -> Result<usize, StorageError> {
        let count = usize::try_from(self.u32()?).map_err(|_| bad(reason))?;
        if entry > 0 && count > self.rest.len() / entry {
            return Err(bad(reason));
        }
        Ok(count)
    }

    fn done(&self) -> Result<(), StorageError> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(bad("a record carried trailing bytes"))
        }
    }
}
