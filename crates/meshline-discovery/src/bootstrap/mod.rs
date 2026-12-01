// SPDX-License-Identifier: GPL-3.0-or-later
//! bootstrap 列表：签名版本链（ADR-0012 第 3 节）。
//!
//! bootstrap 列表不是「一份官方文件」，而是一条**自签名、版本单调、可被任何人转发**的链：
//!
//! - 每个版本带 `prev_hash` 指向上一版，跳过已知历史的版本一律拒收；
//! - 每个版本按对称差预算与 `anchor` 比对，小步改动会累积，不能靠六次「每次换三分之一」洗掉整张表；
//! - 签名来源有两条：创世密钥环 `4-of-7`，或当前列表里的 `≥3` 个不同运营者；升级门槛
//!   （越预算的改动、以及 `anchor` 前移）是 `6-of-7` 加 `3` 个运营者。
//!
//! 分发介质（DNS、IPFS、HTTP 镜像）不在本模块范围内：这里只实现格式与校验。
//!
//! 另一个入口 [`BootstrapList`] 是纯文本的种子清单，用于安装包内置的静态列表与运维手工维护的
//! 兜底清单；它没有签名，只做语法检查，因此**不能**单独用来更新信任。

mod chain;
mod entry;
mod publication;
mod text;
mod wire;

pub use chain::{Chain, GENESIS_KEY_COUNT, GENESIS_THRESHOLD, GenesisKeyring, Rejection, Verdict};
pub use chain::{DRIFT_DENOMINATOR, ESCALATED_THRESHOLD, OPERATOR_THRESHOLD};
pub use entry::{BootstrapEntry, STALE_AFTER_SECONDS};
pub use publication::{BootstrapSignature, Publication};
pub use text::{BootstrapError, BootstrapList};
