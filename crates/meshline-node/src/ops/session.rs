//! 会话材料的交换与收件人侧的解封。
//!
//! 握手是两侧对称的：任一端都可以先把预共享包推过去，也可以向对方要一份。`SessionReady` 让
//! 发起方不必猜「对面什么时候装好了会话」——这正是端到端测试里之前最脆的一段。

use meshline_core::{BlobId, IdentityId, NodeId};
use meshline_crypto::session::PeerTrust;
use meshline_crypto::{MetadataOpener, Opener, PrekeyBundle, SessionHello};

use crate::error::NodeError;
use crate::node::{Node, PEER_BUDGET, now_ms};

/// 每个对端保留几份会话封装密钥（够覆盖「重新握手之后再取旧附件」这种时序）。
const SEAL_HISTORY: usize = 4;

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
        self.remember_seal(sender.id(), session.sealing_secret())
            .await;
        let mut service = self.message.lock().await;
        service.trust_device(sender, device.clone(), contact.registry.clone());
        service.install_session(&device, session);
        Ok(())
    }

    /// 记下一个对端的封装密钥，保留最近几次会话的。
    ///
    /// 附件是用**收到它时那条会话**的密钥封的；重新握手会生成新密钥，若只留最新一份，之前收到的
    /// 附件就再也打不开了。所以按对端保留最近 [`SEAL_HISTORY`] 份，解密时逐一试。
    pub(crate) async fn remember_seal(
        &self,
        peer: IdentityId,
        secret: meshline_crypto::SharedSecret,
    ) {
        let mut seals = self.seals.lock().await;
        let history = seals.entry(peer).or_default();
        if history.len() == SEAL_HISTORY {
            history.remove(0);
        }
        history.push(std::sync::Arc::new(secret));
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
        let secrets = self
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
        let mut last = None;
        for secret in secrets.iter().rev() {
            let opener = Opener::new(
                self.keystore.identity().public(),
                self.keystore.device(),
                secret,
            );
            match MetadataOpener::open(&opener, ciphertext.as_bytes()) {
                Ok(envelope) => return Ok(envelope.payload().to_vec()),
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
