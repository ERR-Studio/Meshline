// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-core
//!
//! 共享类型、标识、错误与服务接缝。对应规格 §7「可扩展性」与 §8「组件关系」：
//! 核心模块的接口必须稳定且窄，新增服务不应迫使内部实现重构。
//!
//! 本 crate 是依赖图的叶子，不依赖任何其他 meshline crate；也因此它是消息服务与存储服务
//! 之间唯一允许出现的接缝（见 [`service`]）。

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod error;
pub mod id;
pub mod service;

pub use error::{Error, Result};
pub use id::{BlobId, DeviceId, IdentityId, MessageId, NodeId};
pub use service::ContentStore;
