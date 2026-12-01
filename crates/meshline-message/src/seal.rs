// SPDX-License-Identifier: GPL-3.0-or-later
//! 封装顺序：正文与信封字段先在端侧封成定长桶，才允许交给账本与传输。
//!
//! 这一层只做两件事——按收件设备调一次 `meshline_crypto` 的封装器，以及把封好的字节包成
//! [`SealedBytes`]。它不生成密钥、不实现任何原语；算法与桶尺寸都由 crypto crate 决定。
//!
//! 每一对设备先建立一次会话（`session::Session`），封装用的共享密钥由那条会话派生
//! （`Session::sealing_secret`，ADR-0009：外层不放封装，否则一次混合封装就会撑爆最小档位）。

use meshline_crypto::{
    DeviceKeys, DevicePublicKeys, EnvelopeFields, IdentityPublic, MetadataOpener, MetadataSealer,
    Opener, SealedEnvelope, Sealer, SharedSecret,
};

use crate::{error::MessageError, port::SealedBytes};

/// 把一段载荷封给某台收件设备。
///
/// 发送方身份、收件方身份与精确时间都连同载荷一起进桶，转发与上链路径上只剩不透明字节。
///
/// # Errors
///
/// 载荷超过最大档位或随机源不可用时返回错误。
pub(crate) fn seal(
    identity: &IdentityPublic,
    device: &DeviceKeys,
    recipient_identity: &IdentityPublic,
    recipient: &DevicePublicKeys,
    secret: &SharedSecret,
    sent_at_ms: u64,
    payload: &[u8],
) -> Result<SealedBytes, MessageError> {
    let fields = EnvelopeFields {
        sender: identity.id(),
        recipient: recipient_identity.id(),
        sent_at_ms,
    };
    let sealer = Sealer::new(identity, device, recipient_identity, recipient, secret);
    Ok(SealedBytes::from_sealed(sealer.seal(&fields, payload)?))
}

/// 解开一段封好的字节。只允许在持有收件设备密钥的端侧调用。
///
/// # Errors
///
/// 不是发给本设备的、被截断或被改动时返回错误。
pub(crate) fn open(
    identity: &IdentityPublic,
    device: &DeviceKeys,
    secret: &SharedSecret,
    sealed: &SealedBytes,
) -> Result<SealedEnvelope, MessageError> {
    Ok(Opener::new(identity, device, secret).open(sealed.as_bytes())?)
}
