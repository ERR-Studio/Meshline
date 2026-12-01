// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-internet
//!
//! 互联网通道：先打洞直连，失败再走可选中继。对应规格「2. 网络层」，时序依据 ADR-0004。
//!
//! - [`InternetChannel`] 是 `meshline_transport::Channel` 的互联网实现。上层只见到通道 trait，
//!   拿不到 libp2p 类型（`C-LINK-2`、`C-NET-3`）。
//! - [`DialPlan`] 固定连接顺序：直连永远第一，中继只是它之后的可选回退（`C-NET-1`、`C-NET-2`）。
//! - [`policy`] 是 ADR-0004 的时序：直连超时 8 s、连续两次 DCUtR 失败、对称 NAT 端口随机化三个
//!   独立回退触发，以及中继会话上每 10 分钟一次的直连探测（中继永不粘住）。
//! - [`sim`] 是确定性的 NAT / 打洞模型，**只用于测试**：真实 NAT 环境没法在 CI 里重现，而回退
//!   时序必须被精确断言。
//!
//! 网络栈由 rust-libp2p 提供：QUIC 与 TCP（Noise + yamux）并行直连、identify、ping 保活、
//! DCUtR 打洞、circuit relay v2 客户端与服务端、以及 `/meshline/frame/1.0.0` 定长帧流协议。

pub mod addr;
mod behaviour;
pub mod channel;
pub mod config;
pub mod dht;
mod driver;
pub mod error;
pub mod identity;
pub mod plan;
pub mod policy;
pub mod sim;
mod state;
mod wait;

pub use addr::{endpoint_of, is_circuit};
pub use channel::InternetChannel;
pub use config::{DEFAULT_MAX_FRAME, InternetConfig, RelayMode};
pub use dht::{
    Admission, DhtConfig, DhtError, DhtHandle, DhtMode, DhtRecord, Publish, RoutingView,
};
pub use error::InternetError;
pub use plan::{DialPlan, Path, RelayAvailability};
pub use policy::{DIRECT_TRANSPORTS, DialPolicy, DirectTransport, Route, Trigger};
