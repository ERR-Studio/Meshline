// SPDX-License-Identifier: GPL-3.0-or-later
//! 对端认证接缝：一片分片只从本端信任的设备那里收，也只交给本端信任的设备。
//!
//! 本 crate 不实现密码学，只定义「你得证明你是谁」这一关的形状。真正的签名与设备登记簿在
//! `meshline-crypto`，由装配层接进来——**没有匿名分片端点**：设备签名过不了这一关的请求会被
//! 明确拒绝，而不是被放进一个只靠链路地址自证的身份里。

use async_trait::async_trait;
use meshline_core::NodeId;

use super::frame::ShardProof;
use crate::StorageError;

/// 一个对端此刻在本端眼里的地位。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PeerStanding {
    /// 是本端记录过的身份，且它用来签名的设备仍在授权期内、未吊销。
    Trusted,
    /// 不认识这个对端，或它拿的设备不在记录里。
    Unknown,
    /// 它的设备被吊销或已过期。
    Revoked,
}

impl PeerStanding {
    /// 这是否是一个可以搬运分片的对端。
    #[must_use]
    pub const fn is_trusted(self) -> bool {
        matches!(self, Self::Trusted)
    }

    /// 给错误信息用的一句话。
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Trusted => "the peer is trusted",
            Self::Unknown => "no contact record authorizes this device",
            Self::Revoked => "the peer's device is revoked or expired",
        }
    }
}

/// 分片搬运的身份关。
#[async_trait]
pub trait PeerAuth: Send + Sync {
    /// 用本端设备钥匙签一段转写。
    ///
    /// # Errors
    ///
    /// 本端设备钥匙不可用（密钥文件缺失、权限不对）时返回错误。绝不返回一个空签名。
    fn prove(&self, transcript: &[u8]) -> Result<ShardProof, StorageError>;

    /// 核对 `node` 送来的一帧确实是它自己签发、且它此刻仍被本端信任。
    async fn standing(&self, node: &NodeId, transcript: &[u8], proof: &ShardProof) -> PeerStanding;
}
