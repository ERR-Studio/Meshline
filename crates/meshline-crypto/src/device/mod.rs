// SPDX-License-Identifier: GPL-3.0-or-later
//! 多设备：设备子密钥、主密钥签发的授权与吊销记录，以及所有设备的登记簿。
//!
//! 规格「多设备」确定的部分在这里全部落地：主密钥授权（[`DeviceAuthorization`]）、
//! 单设备吊销（[`Revocation`]）、未授权设备无收发入口（[`DeviceRegistry`]）。
//! 吊销如何向对端与网络传播（规格 §9#5 的后半段）仍未定，由 ADR 决定；本模块只保证
//! 「本地已知的吊销立刻生效」，不实现任何传播通道。

pub mod authorization;
pub mod descriptor;
pub mod keys;
pub mod public;
pub mod registry;
pub mod revocation;
pub mod validity;

pub use authorization::DeviceAuthorization;
pub use descriptor::{DeviceDescriptor, kem_digest};
pub use keys::{DeviceKeys, KEM_PUBLIC_LEN};
pub use public::DevicePublicKeys;
pub use registry::{DeviceRegistry, DeviceStatus};
pub use revocation::Revocation;
