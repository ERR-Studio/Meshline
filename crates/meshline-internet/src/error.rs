// SPDX-License-Identifier: GPL-3.0-or-later
//! 互联网通道启动失败的原因。
//!
//! 启动期的问题（传输栈、行为组合、身份格式）收敛到这里；运行期的收发失败仍然走上层的
//! [`meshline_transport::ChannelError`]，上层因此不需要认识 libp2p 的类型。

use meshline_transport::{ChannelError, ChannelKind};

use crate::identity::IdentityError;

/// 通道启动或装配失败。
#[derive(Debug, thiserror::Error)]
pub enum InternetError {
    /// 传输栈（TCP、QUIC、监听地址）搭建失败。
    #[error("internet transport setup failed: {0}")]
    Transport(String),
    /// 行为组合（identify、dcutr、relay、stream）搭建失败。
    #[error("internet behaviour setup failed: {0}")]
    Behaviour(String),
    /// 身份不能表示成 Meshline 的 `NodeId`。
    #[error(transparent)]
    Identity(#[from] IdentityError),
}

impl InternetError {
    /// 把传输栈的错误收敛成一句可读的原因。
    pub(crate) fn transport(error: impl std::fmt::Display) -> Self {
        Self::Transport(error.to_string())
    }

    /// 把行为组合的错误收敛成一句可读的原因。
    pub(crate) fn behaviour(error: impl std::fmt::Display) -> Self {
        Self::Behaviour(error.to_string())
    }
}

impl From<InternetError> for ChannelError {
    fn from(_: InternetError) -> Self {
        ChannelError::Unavailable {
            kind: ChannelKind::Internet,
            pending: "internet channel failed to start; see InternetError",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_failures_surface_as_an_unavailable_channel() {
        let error = InternetError::transport("no route to host");
        let channel_error: ChannelError = error.into();
        assert!(matches!(
            channel_error,
            ChannelError::Unavailable {
                kind: ChannelKind::Internet,
                ..
            }
        ));
    }
}
