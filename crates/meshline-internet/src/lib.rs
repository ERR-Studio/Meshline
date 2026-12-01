//! # meshline-internet
//!
//! 互联网通道：先打洞直连，失败再走可选中继。对应规格「2. 网络层」。
//!
//! 已确定的顺序在这里落成真实逻辑（[`DialPlan`]）：直连永远是第一次尝试，中继只是它之后的
//! 回退，且中继不可用时计划仍然完整。真实的 libp2p 接入——DCUtR 打洞与 circuit relay v2——
//! 尚未接线：打洞策略与失败重试见规格 §9 第 3 项，由 ADR 定稿后再实现。

pub mod channel;
pub mod plan;

pub use channel::InternetChannel;
pub use plan::{DialPlan, Path, RelayAvailability};
