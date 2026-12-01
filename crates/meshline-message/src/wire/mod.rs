// SPDX-License-Identifier: GPL-3.0-or-later
//! 封进信封内层的两种载荷：会话正文与投递确认。
//!
//! 外层永远只是一段封好的字节；内层只有在收件端解开信封之后才出现。正文载荷里的消息编号
//! 同时出现在封好的外层与正文内层：外层那份用来认出重复报文，内层那份被会话密钥的 AEAD 绑住。
//! 投递确认载荷**只有**编号——没有时间、没有阅读标记，所以这套线格式没有地方表达「已读」。

mod message;
mod payload;

pub(crate) use message::Message;
pub(crate) use payload::Payload;

use crate::error::MessageError;

/// 线格式版本。
const VERSION: u8 = 1;

fn malformed() -> MessageError {
    MessageError::Crypto(meshline_crypto::CryptoError::Malformed {
        what: "message envelope is truncated or has an unknown tag",
    })
}
