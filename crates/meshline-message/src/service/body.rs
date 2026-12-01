// SPDX-License-Identifier: GPL-3.0-or-later
//! 解开一条会话正文密文：三种会话各用自己那把钥匙，并带回它属于哪个会话。

use std::collections::BTreeMap;

use meshline_core::DeviceId;
use meshline_crypto::{ChannelId, ChannelPost, IdentityPublic, SessionMessage};

use crate::{
    conversation::{ConversationKind, ReceivedScope},
    error::MessageError,
    inbox::Inbox,
    port::SealedBytes,
    seal,
};

use super::MessageService;

/// 按会话种类解开正文密文，返回明文与该消息所属的会话。
pub(super) fn decrypt_body(
    inbox: &mut Inbox,
    owners: &BTreeMap<ChannelId, IdentityPublic>,
    kind: ConversationKind,
    sender_device: DeviceId,
    ciphertext: &[u8],
) -> Result<(Vec<u8>, ReceivedScope), MessageError> {
    match kind {
        ConversationKind::Direct => {
            let message = SessionMessage::from_bytes(ciphertext)?;
            let plaintext = inbox
                .open_direct(&sender_device, &message)
                .ok_or(MessageError::NoSessionKey { kind })??;
            Ok((plaintext, ReceivedScope::Direct))
        }
        ConversationKind::Group => {
            let message = meshline_crypto::SenderKeyMessage::from_bytes(ciphertext)?;
            let group = message.group();
            let chain = inbox
                .chain_mut(group, &sender_device)
                .ok_or(MessageError::NoSessionKey { kind })?;
            Ok((chain.open(&message)?, ReceivedScope::Group(group)))
        }
        ConversationKind::Channel => {
            let post = ChannelPost::from_bytes(ciphertext)?;
            let channel = post.channel();
            let owner = owners
                .get(&channel)
                .ok_or(MessageError::NoSessionKey { kind })?;
            let (key, epoch) = inbox
                .channel_key(&channel)
                .ok_or(MessageError::NoSessionKey { kind })?;
            Ok((
                post.read(owner, key, epoch)?,
                ReceivedScope::Channel(channel),
            ))
        }
    }
}

impl MessageService {
    /// 用本端已登记的封装密钥逐对尝试解开信封。
    ///
    /// 外层不带发送方，所以收件端只能按「哪一对设备的封装密钥能解」来确定是谁发来的；
    /// 这一对设备的数量是本端联系人的数量，不随报文数量增长。
    pub(super) fn open_with_any_pair(
        &self,
        sealed: &SealedBytes,
        now_ms: u64,
    ) -> Result<(meshline_crypto::SealedEnvelope, DeviceId), MessageError> {
        // 当前的一条先试，然后是它替换掉的那一条：重新握手之后，还在路上的确认是用旧密钥封的。
        for (device, slots) in &self.seals {
            for secret in std::iter::once(&slots.current).chain(slots.previous.iter()) {
                if let Ok(envelope) = seal::open(&self.identity, &self.device, secret, sealed) {
                    if envelope.sender_device() != *device {
                        return Err(MessageError::Crypto(
                            meshline_crypto::CryptoError::IdentityMismatch {
                                what: "envelope signer is not the device this secret belongs to",
                            },
                        ));
                    }
                    self.book.require_active(device, now_ms)?;
                    return Ok((envelope, *device));
                }
            }
        }
        Err(MessageError::Crypto(
            meshline_crypto::CryptoError::DecryptionFailed,
        ))
    }

    /// 把一条投递确认封回发送方设备。
    pub(super) fn seal_acknowledgement(
        &self,
        sender: &IdentityPublic,
        sender_device: DeviceId,
        id: meshline_core::MessageId,
        received_at_ms: u64,
    ) -> Result<SealedBytes, MessageError> {
        let secret = self
            .current_seal(&sender_device)
            .ok_or(MessageError::NoSealSecret {
                device: sender_device,
            })?;
        let device = self
            .book
            .device(&sender_device)
            .ok_or(MessageError::UnknownDevice {
                device: sender_device,
            })?;
        let payload = crate::wire::Payload::Delivery { id }.encode();
        seal::seal(
            &self.identity,
            &self.device,
            sender,
            device,
            secret,
            received_at_ms,
            &payload,
        )
    }
}
