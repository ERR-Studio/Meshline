//! 元数据封装的接缝（规格「6. 安全与隐私」）。
//!
//! 规格要求发送方、接收方、时间戳等在报文离开端侧之前就已被加密或混淆，中继与旁观者不得据以
//! 绘制通信关系图谱。具体封装机制尚未确定——见规格 §9 第 8 项，由 ADR 定稿——因此本模块
//! 只给出接口，**没有任何实现**：骨架阶段不允许出现自称可用的封装方案。

use meshline_core::{IdentityId, Result};

/// 一条消息进入转发路径前必须被隐藏的信封字段。
///
/// 这些字段只在端侧存在；封好的字节才是交给传输层与存储层的东西。
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EnvelopeFields {
    /// 发送方身份。
    pub sender: IdentityId,
    /// 接收方身份；群组与 Channel 场景下是会话标识对应的收件集合句柄。
    pub recipient: IdentityId,
    /// 发送方本地时钟，毫秒。规格禁止它明文出现在转发路径上。
    pub sent_at_ms: u64,
}

/// 元数据封装原语。
///
/// 实现必须满足规格 §6：输出不泄漏 [`EnvelopeFields`] 中任何字段，包括长度以外的关联性。
pub trait MetadataSealer: Send + Sync {
    /// 把信封字段封装成不透明字节。
    ///
    /// # Errors
    ///
    /// 缺少会话密钥或密钥已失效时返回错误；不得返回部分明文作为回退。
    fn seal(&self, fields: &EnvelopeFields) -> Result<Vec<u8>>;

    /// 解开不透明字节。只允许在持有会话密钥的端侧调用。
    ///
    /// # Errors
    ///
    /// 密钥不符或数据被截断时返回错误。
    fn open(&self, sealed: &[u8]) -> Result<EnvelopeFields>;
}
