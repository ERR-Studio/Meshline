// SPDX-License-Identifier: GPL-3.0-or-later
//! 会话正文的明文内层：消息编号与正文。

use meshline_core::{IdentityId, MessageId};

use crate::error::MessageError;

use super::malformed;

/// 会话正文的明文内层：消息编号与正文。编号在这里，所以它被会话密钥的 AEAD 绑住。
pub(crate) struct Message {
    pub(crate) id: MessageId,
    pub(crate) body: Vec<u8>,
}

impl Message {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(IdentityId::LEN + self.body.len());
        out.extend_from_slice(self.id.as_bytes());
        out.extend_from_slice(&self.body);
        out
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, MessageError> {
        if bytes.len() < IdentityId::LEN {
            return Err(malformed());
        }
        let mut id = [0u8; IdentityId::LEN];
        id.copy_from_slice(&bytes[..IdentityId::LEN]);
        Ok(Self {
            id: MessageId::from_bytes(id),
            body: bytes[IdentityId::LEN..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn message_roundtrips(
            id in proptest::array::uniform32(any::<u8>()).prop_map(MessageId::from_bytes),
            body in proptest::collection::vec(any::<u8>(), 0..256),
        ) {
            let message = Message { id, body };
            let decoded = Message::decode(&message.encode()).expect("decodes");
            prop_assert_eq!(decoded.id, message.id);
            prop_assert_eq!(decoded.body, message.body);
        }
    }
}
