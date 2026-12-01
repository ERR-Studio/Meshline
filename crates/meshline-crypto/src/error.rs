//! `meshline-crypto` 的失败原因。

use meshline_core::DeviceId;

/// 设备授权与密钥操作可能产生的错误。
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    /// 登记簿中没有这台设备，无法吊销。
    #[error("unknown device: {device}")]
    UnknownDevice {
        /// 被操作的设备。
        device: DeviceId,
    },
    /// 该设备子密钥已被吊销，不得再次授权。
    #[error("device subkey is revoked: {device}")]
    DeviceRevoked {
        /// 被操作的设备。
        device: DeviceId,
    },
}
