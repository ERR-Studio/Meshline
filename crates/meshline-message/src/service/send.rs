// SPDX-License-Identifier: GPL-3.0-or-later
//! 发送侧：先校验具备发送条件，再把正文加密、逐收件设备封成定长桶。
//!
//! 顺序是有意的：会话钥匙（私聊的计数器、群钥链的序号）只能用一次，所以一切可能失败的前置
//! 条件——收件设备是否已知、是否仍在授权期内、有没有封装密钥、附件是否放得进一个桶——都在
//! 加密之前查完。校验通过之后，剩下的只有随机源与封装本身可能失败。

use meshline_core::{BlobId, MessageId};
use meshline_crypto::{DevicePublicKeys, IdentityPublic};

use super::MessageService;
use crate::{
    error::MessageError,
    outbox::{Frame, Outgoing},
    seal,
    session::Outbound,
    state::MessageState,
    wire,
};

/// 最大的封桶档位：crypto 档位表的末项。再大就要走存储层的分片（P5），消息层不分片。
fn largest_bucket() -> usize {
    meshline_crypto::seal::bucket::BUCKETS.len() - 1
}

/// 正文进桶之前要留出的固定开销：外层载荷头、消息编号、各会话自己的 AEAD 附带数据。
///
/// 取值比实测上限宽松（直聊约 70 字节、群组约 110、频道约 210），宁可早一点拒绝，也不要让
/// 「正文太大」这种可以预先判断的错误发生在会话钥匙已经用掉之后。
const SEALED_OVERHEAD: usize = 512;

/// 一个确定的收件目标：设备与它所属的身份。封装密钥按设备标识现取，不在这里另存一份。
struct Target {
    owner: IdentityPublic,
    device: DevicePublicKeys,
}

impl MessageService {
    /// 创建并封装一条消息。
    ///
    /// 顺序固定：校验 → 附件先封装后存放 → 正文加密 → 逐设备封装 → 登记。附件同样先封装再交给
    /// [`crate::port::BlobPort`]；消息里只有引用。
    ///
    /// # Errors
    ///
    /// 编号重复、没有可用收件设备、设备不在联系人簿或已失效、缺少封装密钥、附件超过单个封装桶，
    /// 或封装失败时返回错误；出错时消息不会进入台账，会话钥匙也不会被白白消耗。
    pub fn send(
        &mut self,
        outlet: &mut impl Outbound,
        id: MessageId,
        body: &[u8],
        attachment: Option<&[u8]>,
        sent_at_ms: u64,
    ) -> Result<MessageState, MessageError> {
        if self.outbox.contains_key(&id) || self.inbox.received(&id).is_some() {
            return Err(MessageError::DuplicateMessageId { id });
        }
        // 再核一次权限矩阵：凭证与句柄各自成对有效，不能把在别的会话里签出的凭证拼进这里。
        if !outlet.conversation().may_publish(&outlet.publisher()) {
            return Err(MessageError::NotPermitted {
                actor: outlet.publisher(),
                kind: outlet.conversation().kind(),
                action: crate::conversation::Permission::Publish,
            });
        }
        let capacity = meshline_crypto::seal::payload_capacity(largest_bucket()).unwrap_or(0);
        if body.len() + SEALED_OVERHEAD > capacity {
            return Err(MessageError::BodyTooLarge { size: body.len() });
        }
        if let Some(bytes) = attachment {
            if bytes.len() > capacity {
                return Err(MessageError::AttachmentTooLarge { size: bytes.len() });
            }
        }

        // 无效设备（已吊销、授权过期）从收件集合里剔掉，而不是让整条消息发不出去：群组与
        // Channel 的其余成员设备照常收，只有「一台可送的都没有」才报错，并带上第一张被拒的理由。
        let mut targets = Vec::new();
        let mut skipped = None;
        for device in outlet.devices(&self.book) {
            if device == self.device.id() {
                continue;
            }
            if let Err(reason) = self.book.require_active(&device, sent_at_ms) {
                if skipped.is_none() {
                    skipped = Some(reason);
                }
                continue;
            }
            let owner = *self
                .book
                .identity(&device)
                .ok_or(MessageError::UnknownDevice { device })?;
            let public = self
                .book
                .device(&device)
                .cloned()
                .ok_or(MessageError::UnknownDevice { device })?;
            if !self.seals.contains_key(&device) {
                return Err(MessageError::NoSealSecret { device });
            }
            targets.push(Target {
                owner,
                device: public,
            });
        }
        if targets.is_empty() {
            if let Some(reason) = skipped {
                return Err(reason);
            }
            return Err(MessageError::NoRecipients {
                kind: outlet.conversation().kind(),
            });
        }

        let mut blobs = Vec::with_capacity(targets.len());
        for target in &targets {
            let blob = match attachment {
                Some(bytes) => {
                    Some(self.store_attachment(&target.owner, &target.device, bytes, sent_at_ms)?)
                }
                None => None,
            };
            blobs.push(blob);
        }

        let inner = wire::Message {
            id,
            body: body.to_vec(),
        }
        .encode();
        let ciphertext = outlet.ciphertext(&inner)?;
        let kind = outlet.conversation().kind();

        let mut frames = Vec::with_capacity(targets.len());
        for (target, blob) in targets.iter().zip(blobs) {
            let payload = wire::Payload::Body {
                id,
                kind,
                attachment: blob,
                ciphertext: ciphertext.clone(),
            }
            .encode();
            let secret =
                self.current_seal(&target.device.id())
                    .ok_or(MessageError::NoSealSecret {
                        device: target.device.id(),
                    })?;
            let sealed = seal::seal(
                &self.identity,
                &self.device,
                &target.owner,
                &target.device,
                secret,
                sent_at_ms,
                &payload,
            )?;
            frames.push(Frame::new(target.device.id(), sealed));
        }
        self.outbox.insert(id, Outgoing::new(frames));
        Ok(MessageState::LocalPendingChain)
    }

    fn store_attachment(
        &self,
        owner: &IdentityPublic,
        device: &DevicePublicKeys,
        bytes: &[u8],
        sent_at_ms: u64,
    ) -> Result<BlobId, MessageError> {
        let secret = self
            .current_seal(&device.id())
            .ok_or(MessageError::NoSealSecret {
                device: device.id(),
            })?;
        let sealed = seal::seal(
            &self.identity,
            &self.device,
            owner,
            device,
            secret,
            sent_at_ms,
            bytes,
        )?;
        Ok(self.blobs.put(&sealed)?)
    }
}
