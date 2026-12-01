// SPDX-License-Identifier: GPL-3.0-or-later
//! 一条收到的消息属于哪个会话。
//!
//! 目录里可能同时订阅着同一个所有者的两个频道，也可能同一个人同时在两个群里；解密之后如果
//! 丢掉会话标识，调用方就无从知道该把这条消息归到哪段历史里。这个类型把标识一路带到公开面。

use meshline_crypto::{ChannelId, GroupId};

/// 已收到消息所属的会话。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReceivedScope {
    /// 一对一会话：对端身份就是会话标识。
    Direct,
    /// 群组：群标识由群主公钥与群名派生。
    Group(GroupId),
    /// Channel。
    Channel(ChannelId),
}
