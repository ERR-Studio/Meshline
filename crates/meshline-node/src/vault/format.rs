// SPDX-License-Identifier: GPL-3.0-or-later
//! 密文的字节布局与域分隔标签。
//!
//! 两种布局，区别只在「一个文件一份密文」还是「一条记录一份密文」：
//!
//! ```text
//! 整份文件： [MAGIC 8][VERSION 1][nonce 24][密文+tag]
//! 追加记录： [nonce 24][密文+tag]              （外面再套日志自己的 [u32 长度] 帧）
//! ```
//!
//! 密钥按用途派生（[`crate::vault::StateKey`]），用途同时进附加认证数据（AAD）。于是同一把设备
//! 密钥下，一个会话的密文换到另一个文件里也打不开：AEAD 会先失败。

/// 封盘文件的魔数。明文 TOML、日志、群文件都不以它开头，所以「这一份封过没有」是一眼可判的。
pub(crate) const MAGIC: [u8; 8] = *b"MSHLVLT1";

/// 布局版本。换编码时旧文件可以被明确拒绝，而不是猜。
pub(crate) const VERSION: u8 = 1;

/// XChaCha20-Poly1305 的随机 nonce 宽度（ADR-0006：192 位，允许安全地随机取）。
pub(crate) const NONCE_LEN: usize = 24;

/// Poly1305 认证标签宽度。
pub(crate) const TAG_LEN: usize = 16;

/// 整份文件布局的头部宽度。
pub(crate) const HEADER_LEN: usize = MAGIC.len() + 1 + NONCE_LEN;

/// 追加式日志文件的固定头部。
pub(crate) const STREAM_HEADER: [u8; MAGIC.len() + 1] = *b"MSHLVLT1\x01";

const FILE_CONTEXT: &str = "meshline.vault.file.v1";
const RECORD_CONTEXT: &str = "meshline.vault.record.v1";

/// 这一份字节是不是封盘后的密文。
#[must_use]
pub(crate) fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(&STREAM_HEADER)
}

/// 整份文件布局的附加认证数据。
pub(crate) fn file_aad(purpose: &str) -> Vec<u8> {
    aad(FILE_CONTEXT, purpose)
}

/// 追加记录布局的附加认证数据。
pub(crate) fn record_aad(purpose: &str) -> Vec<u8> {
    aad(RECORD_CONTEXT, purpose)
}

/// 按用途派生这一份文件自己的钥匙（域分隔的 BLAKE3，`meshline-crypto` 的既有原语）。
#[must_use]
pub(crate) fn purpose_key(master: &[u8; 32], purpose: &str) -> [u8; 32] {
    *meshline_crypto::hash::digest(FILE_CONTEXT, &[master, purpose.as_bytes()]).as_bytes()
}

fn aad(context: &str, purpose: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(context.len() + 1 + purpose.len());
    out.extend_from_slice(context.as_bytes());
    out.push(b':');
    out.extend_from_slice(purpose.as_bytes());
    out
}
