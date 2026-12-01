// SPDX-License-Identifier: GPL-3.0-or-later
//! 分片搬运的身份关：本端设备签名 + 联系人簿里的设备登记簿。
//!
//! 一个对端要算「可信任」，必须同时满足两件事：它的通道标识属于联系人簿里的某条记录，且它用来
//! 签这一帧的设备此刻仍被那个身份授权（未吊销、未过期，`C-DEV-1`）。通道只证明「这段字节来自
//! 那个节点」，身份与设备是这一层的事。

use std::sync::Arc;

use async_trait::async_trait;
use meshline_core::NodeId;
use meshline_crypto::CryptoError;
use meshline_storage::{PeerAuth, PeerStanding, ShardProof, StorageError};
use tokio::sync::Mutex;

use crate::contacts::ContactBook;
use crate::keystore::Keystore;
use crate::node::now_ms;

/// 本端身份关。
pub struct NodeAuth {
    keystore: Arc<Keystore>,
    contacts: Arc<Mutex<ContactBook>>,
}

impl NodeAuth {
    /// 用本端密钥与联系人簿装配。
    #[must_use]
    pub fn new(keystore: Arc<Keystore>, contacts: Arc<Mutex<ContactBook>>) -> Arc<Self> {
        Arc::new(Self { keystore, contacts })
    }

    /// 本端设备签发的一帧凭据。
    fn sign(&self, transcript: &[u8]) -> ShardProof {
        ShardProof {
            device: self.keystore.device().id(),
            signature: self.keystore.device().sign_challenge(transcript),
        }
    }
}

#[async_trait]
impl PeerAuth for NodeAuth {
    fn prove(&self, transcript: &[u8]) -> Result<ShardProof, StorageError> {
        Ok(self.sign(transcript))
    }

    async fn standing(&self, node: &NodeId, transcript: &[u8], proof: &ShardProof) -> PeerStanding {
        let book = self.contacts.lock().await;
        let Some(identity) = book.identity_of_node(node) else {
            return PeerStanding::Unknown;
        };
        let Some(contact) = book.get(&identity) else {
            return PeerStanding::Unknown;
        };
        match contact.registry.verify_device_signature(
            &proof.device,
            transcript,
            &proof.signature,
            now_ms(),
        ) {
            Ok(()) => PeerStanding::Trusted,
            Err(CryptoError::DeviceRevoked { .. } | CryptoError::AuthorizationExpired { .. }) => {
                PeerStanding::Revoked
            }
            Err(_) => PeerStanding::Unknown,
        }
    }
}
