// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话材料的交换与收件人侧的解封。
//!
//! 握手是两侧对称的：任一端都可以先把预共享包推过去，也可以向对方要一份。`SessionReady` 让
//! 发起方不必猜「对面什么时候装好了会话」——这正是端到端测试里之前最脆的一段。

use meshline_core::{IdentityId, NodeId};
use meshline_crypto::session::PeerTrust;
use meshline_crypto::{PrekeyBundle, SessionHello};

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
        // 传输层会重发一帧（开流失败可能发生在写了一半之后），所以同一个 hello 可能到两次。
        // 只有**装好之后**才记下原文：先记后装会让一次失败的安装被第二次照原样确认，发送方于是以为
        // 会话已经在对端装好，而实际上对端没有它。
        if self
            .accepted_hello
            .lock()
            .await
            .get(&sender.id())
            .is_some_and(|seen| seen == bytes)
        {
            return Ok(());
        }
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
        drop(service);
        self.accepted_hello
            .lock()
            .await
            .insert(sender.id(), bytes.to_vec());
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
}
