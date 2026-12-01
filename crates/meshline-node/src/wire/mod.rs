// SPDX-License-Identifier: GPL-3.0-or-later
//! 节点在通道上说的话，以及通道的观察与排队包装。
//!
//! 节点是唯一知道「这一段字节是握手、那一段是正文」的地方。交付给传输层的仍然只有两样东西：
//! 一个对端标识和一段字节。头字节只说明用途，不含收发双方、时间戳或任何可绘制关系图谱的字段
//! （`C-SEC-6`）——正文与信封字段都在 `meshline-message` 封好之后才到这一层。

pub(crate) mod bytes;
mod frame;
mod observed;
mod queue;

pub use frame::{MessagePort, NodeFrame, ReplyPort, ShardPort};
pub use observed::{Direction, Observation, ObservedChannel};
pub use queue::InboxQueue;
