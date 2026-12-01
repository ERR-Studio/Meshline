// SPDX-License-Identifier: GPL-3.0-or-later
//! 把一条账本记录写成盘上字节。

use meshline_core::{BlobId, NodeId};

use super::super::{
    ledger::ManagedObject,
    manifest::{ObjectManifest, ShardSlot},
};

/// 记录字节的版本号。
pub(crate) const VERSION: u8 = 1;
/// 记录字节的域分隔标签。
const MAGIC: &[u8; 6] = b"MSHMAN";

/// 把一条记录写成字节。
#[must_use]
pub(crate) fn encode(object: &ManagedObject) -> Vec<u8> {
    let mut out = Vec::with_capacity(256);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&object.next_generation.to_be_bytes());
    match object.deleted {
        Some(deleted) => {
            out.push(1);
            out.extend_from_slice(&deleted.at_ms.to_be_bytes());
        }
        None => out.push(0),
    }
    let superseded = u32::try_from(object.superseded.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&superseded.to_be_bytes());
    for entry in &object.superseded {
        out.extend_from_slice(&entry.superseded_at_ms.to_be_bytes());
        write_manifest(&mut out, &entry.manifest);
    }
    write_manifest(&mut out, &object.current);
    out
}

fn write_manifest(out: &mut Vec<u8>, manifest: &ObjectManifest) {
    out.extend_from_slice(manifest.blob.as_bytes());
    out.extend_from_slice(&manifest.generation.to_be_bytes());
    out.extend_from_slice(&manifest.policy.data_shards().to_be_bytes());
    out.extend_from_slice(&manifest.policy.parity_shards().to_be_bytes());
    out.extend_from_slice(&manifest.ciphertext_len.to_be_bytes());
    out.extend_from_slice(&manifest.stripe_count.to_be_bytes());
    let stripes = u32::try_from(manifest.stripes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&stripes.to_be_bytes());
    for stripe in &manifest.stripes {
        out.extend_from_slice(&stripe.index.to_be_bytes());
        out.extend_from_slice(&stripe.shard_bytes.to_be_bytes());
        let slots = u32::try_from(stripe.slots.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&slots.to_be_bytes());
        for slot in &stripe.slots {
            write_slot(out, slot);
        }
    }
}

fn write_slot(out: &mut Vec<u8>, slot: &ShardSlot) {
    out.extend_from_slice(&slot.index.to_be_bytes());
    out.extend_from_slice(slot.node.as_bytes());
    out.extend_from_slice(slot.digest.as_bytes());
}

/// 一条清单在盘上的最小宽度（用于解码时拒绝离谱的计数）。
pub(crate) const MANIFEST_MIN: usize = BlobId::LEN + 4 + 2 + 2 + 8 + 2 + 4;
/// 一个分片槽位的宽度。
pub(crate) const SLOT_LEN: usize = 2 + NodeId::LEN + crate::shard::DIGEST_LEN;

/// 一条被取代记录的固定前缀宽度。
pub(crate) const SUPERSEDED_PREFIX: usize = 8;
