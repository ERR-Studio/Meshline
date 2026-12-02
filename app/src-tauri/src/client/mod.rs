// SPDX-License-Identifier: GPL-3.0-or-later
//! 外壳的后端层：接缝（`api`）、失败形状（`errors`）、线上形状（`types`、`startup`）、
//! 真实实现（`node`），以及**只在测试里编译**的替身（`standin`、`catalogue`）。

pub mod api;
pub mod errors;
pub mod node;
mod provision;
pub mod startup;
pub mod types;

#[cfg(test)]
pub mod catalogue;
#[cfg(test)]
pub mod standin;

pub use api::ClientApi;
pub use errors::{ClientApiError, ClientApiErrorKind};
pub use node::NodeClientApi;
#[cfg(test)]
pub use standin::StandInClientApi;
pub use startup::{NodeStatus, Provenance, RoleOrigin, RoleSnapshot, Startup};
pub use types::{MessageGapEvent, MessageStateEvent};
