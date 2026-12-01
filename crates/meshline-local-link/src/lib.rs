// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-local-link
//!
//! 蓝牙、Wi-Fi Direct、LoRa 等本地链路，与互联网通道实现同一个 [`meshline_transport::Channel`]。
//! 对应规格「传输层」：即便整个互联网基础设施不可用，设备之间仍须能直连通信，因此这些链路
//! 不以「能访问互联网」为前提（`C-LINK-3`）。
//!
//! 三个部分：
//!
//! - [`profile`]：三条链路真实的 mtu、带宽、时延与丢包量级，来源写在注释里。
//! - [`link`]：`Channel` 实现。真实 OS 绑定尚未接入，收发明确报错并指名欠账。
//! - [`sim`]：**测试传输**。确定性虚拟介质，只给 CI 与测试用，不是网络实现。
//!
//! 真实绑定要做的事见 [`adapters`]：每条链路在 Android、iOS、Windows 上分别要调用哪个平台
//! API，以及未接线时通道返回的错误指向哪一条后续工作。

pub mod adapters;
pub mod link;
pub mod profile;
pub mod sim;

pub use link::{LinkKind, LocalLinkChannel};
pub use profile::LinkProfile;
pub use sim::{SimLink, SimMedium};
