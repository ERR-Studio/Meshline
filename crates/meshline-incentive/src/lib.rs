// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-incentive
//!
//! 贡献事件与链客户端接缝。对应规格「5. 激励层」与「初始 coin 发行」。
//!
//! 规格确定的部分在这里落成类型：可计费贡献有三种（托管、转发、存储），转发与存储并列计费，
//! 发行路径只有创世预挖一条。经济参数、核验方式与链框架则不在本文写死——分别见规格 §9 第 1、
//! 6、7 项，由 ADR 定稿后再实现。本 crate 不含任何汇率、费率或奖励公式。

pub mod contribution;
pub mod error;
pub mod issuance;
pub mod ledger;
pub mod memory;
pub mod receipt;
pub mod submit;
pub mod work;

pub use contribution::{ContributionEvent, ContributionKind, ContributionSink};
pub use error::IncentiveError;
pub use issuance::Issuance;
pub use ledger::{ChainClient, ChainReceipt, TombstoneTarget};
pub use receipt::{PendingReceipt, ReceiptQueue};
pub use submit::{FlushOutcome, ReceiptSubmitter, WorkSubmitter, flush};
pub use work::{WorkId, WorkRecord};
