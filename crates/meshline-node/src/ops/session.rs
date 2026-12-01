//! 会话材料的交换与收件人侧的解封。
//!
//! 握手是两侧对称的：任一端都可以先把预共享包推过去，也可以向对方要一份。`SessionReady` 让
//! 发起方不必猜「对面什么时候装好了会话」——这正是端到端测试里之前最脆的一段。

use meshline_core::{BlobId, IdentityId, NodeId};
use meshline_crypto::session::PeerTrust;
use meshline_crypto::{MetadataOpener, Opener, PrekeyBundle, SessionHello};

use crate::error::NodeError;
use crate::node::{Node, PEER_BUDGET, now_ms};

impl Node {
    /// 记下「对端已经接受会话」。
    pub(crate) async fn mark_ready(&self, from: NodeId) -> Result<(), NodeError> {
        let peer = self
            .contacts
            .lock()
            .await
            .identity_of_node(&from)
            .ok_or_else(|| NodeError::UnknownContact {
                identity: from.to_string(),
            })?;
        let mut ready = self.ready.lock().await;
        if !ready.contains(&peer) {
            ready.push(peer);
        }
        drop(ready);
        self.ready_seen.notify_waiters();
        Ok(())
    }

    /// 在预算内等对端确认它已经接受会话。
    pub(crate) async fn wait_ready(&self, peer: IdentityId) -> Result<(), NodeError> {
        let budget = PEER_BUDGET;
        let wait = async {
            loop {
                if self.ready.lock().await.contains(&peer) {
                    return;
                }
                let notified = self.ready_seen.notified();
                if self.ready.lock().await.contains(&peer) {
                    return;
                }
                notified.await;
            }
        };
        tokio::time::timeout(budget, wait)
            .await
            .map_err(|_| NodeError::Timeout {
                what: "the peer to accept the session",
                after: budget,
            })
    }

    /// 本端的预共享包（给对端建会话用）。
    pub(crate) fn prekey_bytes(&self) -> Result<Vec<u8>, NodeError> {
        let bundle = PrekeyBundle::issue(
            self.keystore.identity().public(),
            self.keystore.device(),
            now_ms(),
        )?;
        Ok(bundle.to_bytes())
    }

    /// 收下对端的预共享包，唤醒在等它的人。
    pub(crate) async fn store_bundle(&self, bytes: &[u8]) -> Result<(), NodeError> {
        let bundle = PrekeyBundle::from_bytes(bytes)?;
        self.bundles
            .lock()
            .await
            .insert(bundle.identity().id(), bundle);
        self.bundle_seen.notify_waiters();
        Ok(())
    }

    /// 在预算内等对端的预共享包。
    pub(crate) async fn wait_bundle(&self, peer: IdentityId) -> Result<PrekeyBundle, NodeError> {
        let budget = PEER_BUDGET;
        let wait = async {
            loop {
                if let Some(bundle) = self.bundles.lock().await.get(&peer).cloned() {
                    return Ok(bundle);
                }
                let notified = self.bundle_seen.notified();
                if let Some(bundle) = self.bundles.lock().await.get(&peer).cloned() {
                    return Ok(bundle);
                }
                notified.await;
            }
        };
        tokio::time::timeout(budget, wait)
            .await
            .map_err(|_| NodeError::Timeout {
                what: "the peer's prekey bundle",
                after: budget,
            })?
    }

    /// 接受对端发来的 hello，建立本端会话。
    pub(crate) async fn accept_hello(&self, bytes: &[u8]) -> Result<(), NodeError> {
        let hello = SessionHello::from_bytes(bytes)?;
        let sender = *hello.identity();
        let contact = self.contact_or_err(sender.id()).await?;
        let trust = PeerTrust::new(&contact.offer, &contact.registry, now_ms());
        let session = hello.accept(
            self.keystore.identity().public(),
            self.keystore.device(),
            &trust,
        )?;
        let device = hello.device().clone();
        self.seals
            .lock()
            .await
            .insert(sender.id(), std::sync::Arc::new(session.sealing_secret()));
        let mut service = self.message.lock().await;
        service.trust_device(sender, device.clone(), contact.registry.clone());
        service.install_session(&device, session);
        Ok(())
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
        let secret = self
            .seals
            .lock()
            .await
            .get(&from)
            .cloned()
            .ok_or(NodeError::NoSession {
                peer: from.to_string(),
            })?;
        let ciphertext =
            self.storage
                .ciphertext(blob)?
                .ok_or(meshline_message::BlobError::Rejected {
                    reason: "the storage plane does not hold this object",
                })?;
        let opener = Opener::new(
            self.keystore.identity().public(),
            self.keystore.device(),
            &secret,
        );
        let envelope = MetadataOpener::open(&opener, ciphertext.as_bytes())?;
        Ok(envelope.payload().to_vec())
    }
}
