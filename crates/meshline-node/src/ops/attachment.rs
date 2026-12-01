// SPDX-License-Identifier: GPL-3.0-or-later
//! 附件的封装密钥与取回：附件按**它到达时那条会话**的密钥封，所以密钥要单独钉住。

use meshline_core::{BlobId, IdentityId};
use meshline_crypto::{MetadataOpener, Opener};

use crate::error::NodeError;
use crate::node::Node;

/// 最多钉住几份「附件已经到、本端还没取回」的封装密钥。
///
/// 钉住的意思是：这条附件的密钥不受握手换代的影响，直到它被取回（或被这条上界挤掉）。
const PINNED_SEALS: usize = 64;

impl Node {
    /// 钉住一条已到附件的封装密钥。
    ///
    /// 附件是用**它到达时那条会话**的密钥封的。只看「最近 N 份会话密钥」会被握手换代挤掉，所以
    /// 到达时就把那条会话的密钥钉在附件上，取回时优先用它。
    pub(crate) async fn pin_seal(&self, peer: IdentityId, blob: BlobId) {
        let Some(secret) = self
            .seals
            .lock()
            .await
            .get(&peer)
            .and_then(|history| history.last().cloned())
        else {
            return;
        };
        let mut pinned = self.pinned_seals.lock().await;
        if pinned.iter().any(|(pinned_blob, _)| *pinned_blob == blob) {
            return;
        }
        if pinned.len() == PINNED_SEALS {
            pinned.remove(0);
        }
        pinned.push((blob, secret));
    }

    /// 取回一条收到的附件并解封成本端明文。
    ///
    /// 解密只发生在持有会话钥匙的端侧（`C-STO-4`）。
    ///
    /// # Errors
    ///
    /// 与发件人没有会话或信封解不开时返回错误；附件不在存储面上时也报错。
    pub async fn load_attachment(
        &self,
        from: IdentityId,
        blob: &BlobId,
    ) -> Result<Vec<u8>, NodeError> {
        let pinned = self
            .pinned_seals
            .lock()
            .await
            .iter()
            .find(|(pinned_blob, _)| pinned_blob == blob)
            .map(|(_, secret)| secret.clone());
        let history = self
            .seals
            .lock()
            .await
            .get(&from)
            .cloned()
            .unwrap_or_default();
        if pinned.is_none() && history.is_empty() {
            return Err(NodeError::NoSession {
                peer: from.to_string(),
            });
        }
        // 先试钉住的那一份（就是附件到达时的会话），再按「从新到旧」试这段历史。
        let secrets: Vec<std::sync::Arc<meshline_crypto::SharedSecret>> = pinned
            .into_iter()
            .chain(history.iter().rev().cloned())
            .collect();
        let ciphertext = self.storage.read_ciphertext(blob).await?.ok_or(
            meshline_message::BlobError::Rejected {
                reason: "the storage plane does not hold this object",
            },
        )?;
        let mut last = None;
        for secret in &secrets {
            let opener = Opener::new(
                self.keystore.identity().public(),
                self.keystore.device(),
                secret,
            );
            match MetadataOpener::open(&opener, ciphertext.as_bytes()) {
                Ok(envelope) => {
                    self.pinned_seals
                        .lock()
                        .await
                        .retain(|(pinned_blob, _)| pinned_blob != blob);
                    return Ok(envelope.payload().to_vec());
                }
                Err(error) => last = Some(error),
            }
        }
        Err(last.map_or(
            NodeError::NoSession {
                peer: from.to_string(),
            },
            NodeError::Crypto,
        ))
    }
}
