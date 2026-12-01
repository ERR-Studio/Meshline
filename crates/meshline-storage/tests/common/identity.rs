// SPDX-License-Identifier: GPL-3.0-or-later
//! 测试替身的身份：一张「谁是谁、谁被信任」的表，以及一帧一签的签名。
//!
//! 唯一的替身是**密码学**：这里用逐字节混合代替 Ed25519 签名（本 crate 不做密码学，真签名在
//! `meshline-node` 的端到端测试里跑真钥匙）。签名仍然覆盖整段转写，所以「换个键、换个随机数
//! 就是另一段字节」这件事照样成立。

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use meshline_core::{DeviceId, NodeId};
use meshline_storage::{PeerAuth, PeerStanding, ShardProof};

/// 一次 `prove` 的签名（测试替身：每个字节都参与，签名的内容不会白签）。
pub fn sign(secret: u8, transcript: &[u8]) -> [u8; 64] {
    let mut out = [0_u8; 64];
    for (index, byte) in transcript.iter().enumerate() {
        out[index % 64] = out[index % 64].wrapping_mul(31).wrapping_add(byte ^ secret);
    }
    out
}

struct Entry {
    device: DeviceId,
    secret: u8,
    trusted: bool,
}

/// 一张「谁是谁、谁被信任」的表，测试可以随时改。
#[derive(Default)]
pub struct Directory {
    entries: Mutex<BTreeMap<NodeId, Entry>>,
}

impl Directory {
    /// 登记一个对端。
    pub fn add(&self, node: NodeId, device: DeviceId, secret: u8) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.insert(
                node,
                Entry {
                    device,
                    secret,
                    trusted: true,
                },
            );
        }
    }

    /// 把某个对端标成已吊销。
    pub fn revoke(&self, node: &NodeId) {
        if let Ok(mut entries) = self.entries.lock() {
            if let Some(entry) = entries.get_mut(node) {
                entry.trusted = false;
            }
        }
    }
}

/// 一个端点的身份关。
pub struct Auth {
    node: NodeId,
    device: DeviceId,
    secret: u8,
    directory: Arc<Directory>,
}

impl Auth {
    /// 用本端标识与共享的表建一个身份关。
    pub fn new(node: NodeId, device: DeviceId, secret: u8, directory: Arc<Directory>) -> Arc<Self> {
        Arc::new(Self {
            node,
            device,
            secret,
            directory,
        })
    }

    /// 本端标识。
    pub fn node(&self) -> NodeId {
        self.node
    }

    /// 本端设备。
    pub fn device(&self) -> DeviceId {
        self.device
    }

    /// 共享的信任表。
    pub fn directory(&self) -> &Arc<Directory> {
        &self.directory
    }
}

#[async_trait]
impl PeerAuth for Auth {
    fn prove(&self, transcript: &[u8]) -> Result<ShardProof, meshline_storage::StorageError> {
        Ok(ShardProof {
            device: self.device,
            signature: sign(self.secret, transcript),
        })
    }

    async fn standing(&self, node: &NodeId, transcript: &[u8], proof: &ShardProof) -> PeerStanding {
        let Ok(entries) = self.directory.entries.lock() else {
            return PeerStanding::Unknown;
        };
        let Some(entry) = entries.get(node) else {
            return PeerStanding::Unknown;
        };
        if entry.device != proof.device {
            return PeerStanding::Unknown;
        }
        if !entry.trusted {
            return PeerStanding::Revoked;
        }
        if sign(entry.secret, transcript) == proof.signature {
            PeerStanding::Trusted
        } else {
            PeerStanding::Unknown
        }
    }
}
