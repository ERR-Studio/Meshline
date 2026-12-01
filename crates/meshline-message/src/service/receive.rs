// SPDX-License-Identifier: GPL-3.0-or-later
//! 收件端：受理一条入站报文，产出「收到的消息」或「投递被确认」，并回一条封好的确认。
//!
//! 传输层会丢包、重复与乱序，所以受理必须幂等：正文载荷里带着消息编号（封好的外层，由信封
//! AEAD 认证），重复报文据此直接认出是哪一条并要求重发确认，不会再去解密——会话计数器会拒绝
//! 第二次相同的明文，靠它去重会让重发的报文永远拿不到确认。

use meshline_core::MessageId;
use meshline_transport::Channel;

use super::MessageService;
use super::body::decrypt_body;
use super::delivery::Delivery;
use crate::{
    conversation::{ConversationKind, ReceivedScope},
    error::MessageError,
    inbox::ReceivedMessage,
    port::SealedBytes,
    state::{DeliveryConfirmation, MessageState},
    wire,
};

/// 受理一条入站报文的结果。
#[derive(Debug)]
pub enum Received {
    /// 一条新的消息，附带要回给发送方的投递确认。
    Message {
        /// 解开并校验过的消息。
        message: ReceivedMessage,
        /// 要交给传输层的确认报文。
        acknowledgement: Option<Delivery>,
    },
    /// 已经受理过的报文又到了一次（传输层重复）。确认重新封一份再发。
    Duplicate {
        /// 早先受理的消息。
        id: MessageId,
        /// 可以重发的确认报文。
        acknowledgement: Option<Delivery>,
    },
    /// 收到的是别人发来的投递确认：这条消息的状态可能因此改变。
    Delivery {
        /// 被确认的消息。
        id: MessageId,
        /// 确认之后的状态。
        state: MessageState,
    },
}

impl MessageService {
    /// 取下一条入站报文并受理。
    ///
    /// # Errors
    ///
    /// 通道失败、信封解不开、发送方设备不在联系人簿或已吊销/过期、内层签名不符、线格式非法，
    /// 或本端缺少对应的会话钥匙时返回错误；本端状态不变。
    pub async fn receive(
        &mut self,
        channel: &dyn Channel,
        received_at_ms: u64,
    ) -> Result<Received, MessageError> {
        let inbound = channel.recv().await?;
        let sealed = SealedBytes::from_sealed(inbound.payload);
        let (envelope, sender_device) = self.open_with_any_pair(&sealed, received_at_ms)?;
        let device =
            self.book
                .device(&sender_device)
                .cloned()
                .ok_or(MessageError::UnknownDevice {
                    device: sender_device,
                })?;
        let sender = *self
            .book
            .identity(&sender_device)
            .ok_or(MessageError::UnknownDevice {
                device: sender_device,
            })?;
        if sender.id() != envelope.fields().sender {
            return Err(MessageError::Crypto(
                meshline_crypto::CryptoError::IdentityMismatch {
                    what: "envelope sender does not own the signing device",
                },
            ));
        }
        envelope.authenticate(device.descriptor())?;

        match wire::Payload::decode(envelope.payload())? {
            wire::Payload::Delivery { id } => {
                let outgoing = self
                    .outbox
                    .get_mut(&id)
                    .ok_or(MessageError::UnknownMessage { id })?;
                let confirmation = DeliveryConfirmation::new(id, sender_device);
                let advanced = outgoing.receiver_confirmed(&id, &confirmation)?;
                let state = advanced.unwrap_or_else(|| outgoing.state());
                Ok(Received::Delivery { id, state })
            }
            wire::Payload::Body {
                id,
                kind,
                attachment,
                ciphertext,
            } => {
                if self.inbox.received(&id).is_some() {
                    let acknowledgement =
                        self.seal_acknowledgement(&sender, sender_device, id, received_at_ms)?;
                    return Ok(Received::Duplicate {
                        id,
                        acknowledgement: Some(Delivery::new(
                            sender_device,
                            inbound.from,
                            acknowledgement,
                        )),
                    });
                }
                let (plaintext, scope) = decrypt_body(
                    &mut self.inbox,
                    &self.channel_owners,
                    kind,
                    sender_device,
                    &ciphertext,
                )?;
                // 成员门：不在群里的身份发来的群消息一律拒绝——只靠发送端自觉不够，被移出的一方
                // 可能还留着旧钥匙，封得出能被解开的密文。名单由节点在每次群记录应用之后刷新。
                //
                // 没有名单就是**关着**的：名单由装配层在装上群（或重启恢复群）时登记，查不到名单说明
                // 本端根本不该认这个会话的发言。查不到就放行会让门在重启之后失效——那正是它要防的。
                if let ReceivedScope::Group(group) = scope {
                    let members =
                        self.group_members
                            .get(&group)
                            .ok_or(MessageError::NotPermitted {
                                actor: sender.id(),
                                kind: ConversationKind::Group,
                                action: crate::conversation::Permission::Publish,
                            })?;
                    if !members.contains(&sender.id()) {
                        return Err(MessageError::NotPermitted {
                            actor: sender.id(),
                            kind: ConversationKind::Group,
                            action: crate::conversation::Permission::Publish,
                        });
                    }
                }
                let decoded = wire::Message::decode(&plaintext)?;
                if decoded.id != id {
                    return Err(MessageError::Crypto(
                        meshline_crypto::CryptoError::IdentityMismatch {
                            what: "outer message id does not match the sealed body",
                        },
                    ));
                }
                let acknowledgement =
                    self.seal_acknowledgement(&sender, sender_device, id, received_at_ms)?;
                let message = ReceivedMessage::new(
                    id,
                    sender.id(),
                    sender_device,
                    kind,
                    scope,
                    attachment,
                    decoded.body,
                );
                self.inbox.store(message.clone());
                Ok(Received::Message {
                    message,
                    acknowledgement: Some(Delivery::new(
                        sender_device,
                        inbound.from,
                        acknowledgement,
                    )),
                })
            }
        }
    }
}
