// SPDX-License-Identifier: GPL-3.0-or-later
//! # meshline-node
//!
//! 所有角色运行的唯一二进制：角色配置、身份落盘与服务装配。对应规格「统一二进制与角色配置」
//! 与「8. 组件关系」——角色只决定启用哪些职责，不决定编译出哪一个二进制（`C-ROLE-1`、`C-ROLE-2`）。
//!
//! - [`config`]：TOML 配置（ADR-0013）。角色只来自这里，没有 `--role` 开关，未知键报错。
//! - [`ceremony`]：创世仪式（ADR-0012 §5）。生成七把创世密钥、签发创世版本，写出公开构件与
//!   0600 的私钥文件；节点运行期只读公开构件。
//! - [`vault`]：本端状态落盘加密。密钥来自 OS 密钥库或口令，状态文件（含身份密钥）全部密文。
//! - [`keystore`]：主密钥与设备子密钥落盘，权限 0600，缺失时报错而不是悄悄换一个身份。
//! - [`contacts`]：线下交换来的联系人，死在本地（`C-ID-1`）。
//! - [`conversation`]：三种会话共用的可解析标识；[`history`]：每个会话一份落盘的只追加日志。
//! - [`storage`]：内容存放面，把消息服务的附件密文交给真正的存储服务。
//! - [`ledger`]：账本接缝的内存实现，等自建链客户端替换（见该文件顶部的替换点说明）。
//! - [`node`]：装配顺序与生命周期；[`ops`] 是节点对外做的事；[`serve`] 是服务循环。
//!   [`NodeEvent`] 是节点推给驱动它的客户端的事件流（外壳显示收到的消息靠它，不轮询）。
//!
//! 装配顺序固定为：身份、联系人、存储服务、账本接缝、消息服务、传输通道、发现。任何一步不可用
//! 就启动失败——节点不在「少了一半服务但看起来正常」的状态下运行。

pub mod ceremony;
pub mod config;
pub mod contacts;
pub mod conversation;
pub mod error;
pub mod hex;
pub mod history;
pub mod keystore;
pub mod ledger;
pub mod node;
pub mod ops;
pub mod roles;
pub mod storage;
pub mod transport;
pub mod vault;
pub mod wire;

mod fs_sync;
mod serve;

pub use config::NodeConfig;
pub use error::NodeError;
pub use node::Node;
pub use node::channels::ChannelView;
pub use node::conversations::ConversationSummary;
pub use node::events::NodeEvent;
pub use node::groups::GroupView;
pub use roles::{Capability, Role, RoleConfig};
