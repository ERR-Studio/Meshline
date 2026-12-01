// SPDX-License-Identifier: GPL-3.0-or-later
//! 四类结构化负载的字段（ADR-0012 第 2 节表格）。
//!
//! 字段只有可达性、容量与时间提示：没有好友、没有成员、没有订阅者，也没有会话标识（`C-SEC-8`）。

/// 一条 `peer` 记录：多地址、观察到的地址、下一次打洞时间。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PeerInfo {
    /// 该节点宣称可用的多地址串。
    pub addresses: Vec<String>,
    /// 别人观察到的、可供打洞尝试的地址。
    pub observed: Vec<String>,
    /// 下一次打洞的 Unix 秒；0 表示不打算主动打洞。
    pub next_punch_at: u64,
}

/// 一条 `relay` 记录。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RelayInfo {
    /// 中继的多地址串。
    pub addresses: Vec<String>,
    /// 容量档（0 表示未声明）。
    pub tier: u8,
    /// 价格提示档；具体费率属于未定经济政策（`C-INC-7`），这里只是一个档位。
    pub price_hint: u8,
    /// hop 协议名。
    pub hop_protocol: String,
}

/// 一条 `storage` 记录。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct StorageInfo {
    /// 存储节点的多地址串。
    pub addresses: Vec<String>,
    /// 剩余容量档。
    pub free_tier: u8,
    /// 质押地址（链上地址的 32 字节形式）。
    pub stake: [u8; 32],
}

/// 一条按天换键的记录：频道描述符与订阅请求队列共用这个形状。
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ChannelInfo {
    /// 频道标识。
    pub channel_id: [u8; 32],
    /// 天序号，与键里的那一份必须一致。
    pub day: u32,
    /// 不透明负载：频道描述符，或订阅请求指针队列。
    pub body: Vec<u8>,
}
