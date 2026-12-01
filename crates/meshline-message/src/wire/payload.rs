// SPDX-License-Identifier: GPL-3.0-or-later
//! 解开信封后看到的载荷。

use meshline_core::{BlobId, IdentityId, MessageId};

use crate::conversation::ConversationKind;
use crate::error::MessageError;

use super::VERSION;
use super::malformed;

/// 正文载荷标签。
const TAG_BODY: u8 = 0;
/// 投递确认载荷标签。
const TAG_DELIVERY: u8 = 1;

/// 解开信封后看到的内层载荷。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Payload {
    /// 会话正文。附件只有引用，且引用本身也在封好的外层里。
    Body {
        /// 消息编号。放在外层（封好的信封里）是为了让重复报文不必解密就能认出是哪一条：
        /// 会话计数器会拒绝第二次相同的明文，若只能解密后才认编号，重发的报文就永远拿不到确认。
        id: MessageId,
        /// 会话种类，决定用哪把钥匙解下面的密文。
        kind: ConversationKind,
        /// 附件引用；没有附件时为空。
        attachment: Option<BlobId>,
        /// 该会话自己的密文外壳。
        ciphertext: Vec<u8>,
    },
    /// 投递确认：只表示「这条消息到了我这台设备」。
    Delivery {
        /// 被确认的消息编号。
        id: MessageId,
    },
}

impl Payload {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(VERSION);
        match self {
            Self::Body {
                id,
                kind,
                attachment,
                ciphertext,
            } => {
                out.push(TAG_BODY);
                out.extend_from_slice(id.as_bytes());
                out.push(kind.tag());
                match attachment {
                    Some(blob) => {
                        out.push(1);
                        out.extend_from_slice(blob.as_bytes());
                    }
                    None => out.push(0),
                }
                out.extend_from_slice(ciphertext);
            }
            Self::Delivery { id } => {
                out.push(TAG_DELIVERY);
                out.extend_from_slice(id.as_bytes());
            }
        }
        out
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, MessageError> {
        let version = *bytes.first().ok_or(malformed())?;
        if version != VERSION {
            return Err(malformed());
        }
        let tag = *bytes.get(1).ok_or(malformed())?;
        match tag {
            TAG_BODY => {
                let id_bytes = bytes.get(2..2 + IdentityId::LEN).ok_or(malformed())?;
                let mut id = [0u8; IdentityId::LEN];
                id.copy_from_slice(id_bytes);
                let id = MessageId::from_bytes(id);
                let kind = ConversationKind::from_tag(
                    *bytes.get(2 + IdentityId::LEN).ok_or(malformed())?,
                )?;
                let has_blob = *bytes.get(3 + IdentityId::LEN).ok_or(malformed())?;
                let rest = bytes.get(4 + IdentityId::LEN..).ok_or(malformed())?;
                if has_blob == 0 {
                    Ok(Self::Body {
                        id,
                        kind,
                        attachment: None,
                        ciphertext: rest.to_vec(),
                    })
                } else {
                    if has_blob != 1 || rest.len() < IdentityId::LEN {
                        return Err(malformed());
                    }
                    let mut blob = [0u8; IdentityId::LEN];
                    blob.copy_from_slice(&rest[..IdentityId::LEN]);
                    Ok(Self::Body {
                        id,
                        kind,
                        attachment: Some(BlobId::from_bytes(blob)),
                        ciphertext: rest[IdentityId::LEN..].to_vec(),
                    })
                }
            }
            TAG_DELIVERY => {
                let rest = bytes.get(2..).ok_or(malformed())?;
                if rest.len() != IdentityId::LEN {
                    return Err(malformed());
                }
                let mut id = [0u8; IdentityId::LEN];
                id.copy_from_slice(rest);
                Ok(Self::Delivery {
                    id: MessageId::from_bytes(id),
                })
            }
            other => Err(MessageError::UnknownConversationKind { tag: other }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn any_id() -> impl Strategy<Value = [u8; IdentityId::LEN]> {
        proptest::array::uniform32(any::<u8>())
    }

    fn any_payload() -> impl Strategy<Value = Payload> {
        let body = (
            any_id().prop_map(MessageId::from_bytes),
            prop_oneof![Just(0u8), Just(1u8), Just(2u8)]
                .prop_map(|tag| ConversationKind::from_tag(tag).expect("known tag")),
            proptest::option::of(any_id().prop_map(BlobId::from_bytes)),
            proptest::collection::vec(any::<u8>(), 0..256),
        )
            .prop_map(|(id, kind, attachment, ciphertext)| Payload::Body {
                id,
                kind,
                attachment,
                ciphertext,
            });
        let delivery = any_id().prop_map(|id| Payload::Delivery {
            id: MessageId::from_bytes(id),
        });
        prop_oneof![body, delivery]
    }

    proptest! {
        #[test]
        fn payload_roundtrips(payload in any_payload()) {
            let encoded = payload.encode();
            prop_assert_eq!(Payload::decode(&encoded).expect("decodes"), payload);
        }

        #[test]
        fn truncated_payloads_never_panic(payload in any_payload()) {
            let encoded = payload.encode();
            for cut in 0..encoded.len() {
                let _ = Payload::decode(&encoded[..cut]);
            }
        }
    }
}
