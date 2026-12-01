// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条本端账本记录的线上形状（盘上也是这一份字节）。
//!
//! 清单是「怎么把分片拼回去」的记忆。它和分片一样必须活过一次重启：分片都在盘上而清单不在，
//! 对象就等于丢了——每个字节都在，却没人知道它由哪些片、按什么参数拼起来。
//!
//! 编码是定长的、带版本号的二进制，没有自描述字段：解码器对任何越界、任何未知版本都直接拒绝，
//! 不为不可信的字节猜一个长度去分配内存。

mod decode;
mod encode;

pub(crate) use decode::decode;
pub(crate) use encode::encode;

#[cfg(test)]
mod tests {
    use meshline_core::{BlobId, NodeId};

    use super::*;
    use crate::{
        ErasurePolicy,
        delete::SoftDelete,
        ledger::ManagedObject,
        manifest::{ObjectManifest, ShardSlot, StripeLayout},
        shard::ShardDigest,
        supersede::SupersededManifest,
    };

    fn manifest(generation: u32) -> ObjectManifest {
        ObjectManifest {
            blob: BlobId::from_bytes([0x11; BlobId::LEN]),
            generation,
            policy: ErasurePolicy::new(2, 1).expect("valid policy"),
            ciphertext_len: 4096,
            stripe_count: u16::try_from(1).expect("fits"),
            stripes: vec![StripeLayout {
                index: 0,
                shard_bytes: 2048,
                slots: vec![ShardSlot {
                    index: 1,
                    node: NodeId::from_bytes([0x22; NodeId::LEN]),
                    digest: ShardDigest::from_bytes([0x33; crate::shard::DIGEST_LEN]),
                }],
            }],
        }
    }

    fn object() -> ManagedObject {
        let current = manifest(1);
        ManagedObject {
            superseded: vec![SupersededManifest {
                manifest: manifest(0),
                superseded_at_ms: 7,
            }],
            deleted: Some(SoftDelete::new(current.blob, 9)),
            current,
            next_generation: 2,
        }
    }

    #[test]
    fn a_record_survives_a_round_trip() {
        let bytes = encode(&object());
        let back = decode(&bytes).expect("decodes");
        assert_eq!(back.current, object().current);
        assert_eq!(back.next_generation, 2);
        assert_eq!(back.superseded.len(), 1, "the retired generation is kept");
        assert_eq!(back.deleted.map(|deleted| deleted.at_ms), Some(9));
        assert_eq!(encode(&back), bytes, "encoding is a fixed point");
    }

    #[test]
    fn a_truncated_record_is_refused() {
        let bytes = encode(&object());
        for len in [0, 3, 6, 7, bytes.len() - 1] {
            assert!(
                decode(&bytes[..len]).is_err(),
                "a record of {len} bytes must not decode"
            );
        }
    }

    #[test]
    fn an_unknown_version_is_refused() {
        let mut bytes = encode(&object());
        bytes[6] = 2;
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn trailing_bytes_are_refused() {
        let mut bytes = encode(&object());
        bytes.push(0);
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn a_count_larger_than_the_rest_is_refused_without_allocating() {
        let mut bytes = encode(&object());
        // 头部之后紧接着被替代清单的条数：把它写成一个天文数字。
        let count_at = 6 + 1 + 4 + 1 + 8;
        bytes[count_at..count_at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(decode(&bytes).is_err());
    }
}
