//! 封装与解封共用的派生步骤。

use alloc::vec::Vec;

use crate::{agreement::SharedSecret, error::Result, hash, seed::random};

pub(crate) fn recipient_tag(
    secret: &SharedSecret,
    recipient_device: meshline_core::DeviceId,
) -> [u8; 8] {
    hash::digest8(
        "meshline.seal.tag.v1",
        &[secret.as_bytes(), recipient_device.as_bytes()],
    )
}

pub(crate) fn wrap_key(secret: &SharedSecret, tag: &[u8; 8]) -> [u8; 32] {
    *hash::digest("meshline.seal.wrap.v1", &[secret.as_bytes(), tag]).as_bytes()
}

pub(crate) fn content_nonce(content_key: &[u8]) -> [u8; 24] {
    let digest = hash::digest("meshline.seal.content.nonce.v1", &[content_key]);
    let mut nonce = [0u8; 24];
    nonce.copy_from_slice(&digest.as_bytes()[..24]);
    nonce
}

/// 生成 `len` 字节的密码学随机填充。
pub(crate) fn random_fill(len: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        let chunk: [u8; 256] = random()?;
        let take = core::cmp::min(256, len - out.len());
        out.extend_from_slice(&chunk[..take]);
    }
    Ok(out)
}
