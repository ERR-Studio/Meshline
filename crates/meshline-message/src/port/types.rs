// SPDX-License-Identifier: GPL-3.0-or-later
//! 只装密文的载荷类型：封好的字节、账本记录、落账凭证与墓碑标记。

/// 一段已经过端侧封装的字节：正文与信封字段都在里面，外面什么都看不出来。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SealedBytes(Vec<u8>);

impl SealedBytes {
    /// 由封好的字节构造。
    ///
    /// 调用方必须已经用一个封装器（`meshline_crypto` 的 `Sealer`）封过；本 crate 内部只在
    /// 封装之后构造它，任何明文都不会经过这个类型。
    #[must_use]
    pub fn from_sealed(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// 借出字节。转发、存放与上链路径上传递的就是这些字节。
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

/// 交给账本的一条消息记录。
///
/// 只装封好的字节：没有发送方、接收方、时间戳，也没有会话标识。账本据此留痕，却画不出关系图。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LedgerRecord {
    frames: Vec<SealedBytes>,
}

impl LedgerRecord {
    pub(crate) fn new(frames: Vec<SealedBytes>) -> Self {
        Self { frames }
    }

    /// 这条记录要落账的全部封好字节，每个收件设备一段。
    #[must_use]
    pub fn frames(&self) -> &[SealedBytes] {
        &self.frames
    }
}

/// 一次上链被接受后的凭证。只有拿到它才能把消息推进到「已上链待投递」。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LedgerAnchor {
    /// 链上的高度，用于之后对账。
    pub height: u64,
}

impl LedgerAnchor {
    /// 构造一个凭证。链客户端在记录真正落账后返回它。
    #[must_use]
    pub const fn new(height: u64) -> Self {
        Self { height }
    }
}

/// 软删除的链上墓碑（规格 §3：本端隐藏、链上留痕、不做服务端撤回）。
///
/// 只有一条不透明标记：账本留了痕，却拿不到消息编号与会话标识。编号与标记的对应关系
/// 只留在本端。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TombstoneRecord {
    marker: [u8; 32],
}

impl TombstoneRecord {
    pub(crate) fn new(marker: [u8; 32]) -> Self {
        Self { marker }
    }

    /// 由消息编号推出墓碑标记。
    ///
    /// 标记是编号的域分隔摘要，不是编号本身：账本只该知道「有人删过一份内容」，不该拿到
    /// 一张能对上消息编号的索引。
    pub(crate) fn for_message(id: &meshline_core::MessageId) -> Self {
        Self::new(
            *meshline_crypto::digest("meshline.message.tombstone.v1", &[id.as_bytes()]).as_bytes(),
        )
    }

    /// 墓碑标记。
    ///
    /// **它必须保持不可逆。** 规格要求软删除「链上留痕」，也就是留一条「这次删除发生过」的
    /// 痕迹；把消息编号直接写进墓碑，等于在公开账本上给每条被删消息建一张可读索引，正好是
    /// 规格 §6 禁止的那种可用于绘制通信关系图谱的元数据（C-SEC-6）。编号到标记的对应关系
    /// 只留在本端，需要核对时在本端算一遍即可。
    ///
    /// 因此不要把这里「修正」成返回消息编号，也不要把编号与标记一起写入账本：那样两个字段
    /// 拼起来就能反查。要改这条约定，先改规格。
    #[must_use]
    pub const fn marker(&self) -> &[u8; 32] {
        &self.marker
    }
}
