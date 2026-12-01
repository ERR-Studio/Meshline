//! # meshline-message
//!
//! 消息微服务：三种会话、三态状态机、软删除。对应规格「3. 消息层」「会话类型」
//! 「群组聊天」「消息状态机」。
//!
//! 与存储服务并行：正文以密文形式交给 [`meshline_core::ContentStore`]，本 crate 不依赖
//! `meshline-storage`。它不做服务端撤回，也不做已读回执——这两件事在类型层面没有入口。
//! 群组与 Channel 的密钥分发见规格 §9 第 9 项，尚未实现。

pub mod conversation;
pub mod error;
pub mod service;
pub mod state;

pub use conversation::{Conversation, ConversationKind, Participant};
pub use error::MessageError;
pub use service::MessageService;
pub use state::{MessageState, Milestone};
