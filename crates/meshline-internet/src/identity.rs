// SPDX-License-Identifier: GPL-3.0-or-later
//! `NodeId` 与 libp2p `PeerId` 的互相转换。
//!
//! 这是整个 crate 里唯一知道两者关系的文件。上层只会看到 [`NodeId`]（32 字节），因此任何
//! libp2p 类型都不会漏到消息层或存储层（`C-LINK-2`、`C-NET-3`）。
//!
//! 映射是精确的：Meshline 的 `NodeId` 取节点 libp2p 身份的 **ed25519 公钥 32 字节**，而
//! ed25519 的 `PeerId` 就是该公钥的内联多哈希编码。两个方向都无损，不需要哈希或截断，也
//! 不引入任何自造密码学。非 ed25519 的 libp2p 身份会被拒绝并说明原因——本 crate 生成的
//! 身份始终是 ed25519。

use libp2p::PeerId;
use libp2p::identity::{Keypair, PublicKey, ed25519};
use libp2p::multihash::Multihash;
use meshline_core::NodeId;

/// 转换失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    /// 对方不是 ed25519 身份，无法表示成 32 字节的 `NodeId`。
    #[error("peer {peer} does not use an ed25519 transport identity")]
    NotEd25519 {
        /// 出问题的 libp2p 身份。
        peer: PeerId,
    },
    /// 字节不是合法的 ed25519 公钥。
    #[error("node id is not a valid ed25519 public key")]
    InvalidPublicKey,
}

/// 把一个 libp2p 身份换成本端使用的 [`NodeId`]。
///
/// # Errors
///
/// 身份不是 ed25519 时返回 [`IdentityError::NotEd25519`]。
pub fn node_id_of(peer: PeerId) -> Result<NodeId, IdentityError> {
    let multihash: Multihash<64> = peer.into();
    let public = PublicKey::try_decode_protobuf(multihash.digest())
        .map_err(|_| IdentityError::NotEd25519 { peer })?;
    // 这里的 to_bytes() 就是 32 字节公钥，长度在类型上固定。
    let key = public
        .try_into_ed25519()
        .map_err(|_| IdentityError::NotEd25519 { peer })?;
    Ok(NodeId::from_bytes(key.to_bytes()))
}

/// 把一个 [`NodeId`] 换回 libp2p 的 `PeerId`。
///
/// # Errors
///
/// 字节不是合法的 ed25519 公钥时返回 [`IdentityError::InvalidPublicKey`]。
pub fn peer_id_of(node: NodeId) -> Result<PeerId, IdentityError> {
    let key = ed25519::PublicKey::try_from_bytes(node.as_bytes())
        .map_err(|_| IdentityError::InvalidPublicKey)?;
    Ok(PeerId::from_public_key(&PublicKey::from(key)))
}

/// 本端身份对应的 [`NodeId`]。
///
/// # Errors
///
/// 密钥对不是 ed25519 时返回 [`IdentityError::NotEd25519`]。
pub fn node_id_of_keypair(key: &Keypair) -> Result<NodeId, IdentityError> {
    node_id_of(key.public().to_peer_id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_and_peer_ids_roundtrip_exactly() {
        for _ in 0..8 {
            let key = Keypair::generate_ed25519();
            let peer = key.public().to_peer_id();
            let node = node_id_of(peer).expect("ed25519 identity");
            assert_eq!(node.as_bytes(), &ed25519_bytes(&key));
            assert_eq!(peer_id_of(node).expect("valid"), peer);
            assert_eq!(node_id_of_keypair(&key).expect("ed25519"), node);
        }
    }

    fn ed25519_bytes(key: &Keypair) -> [u8; 32] {
        key.public()
            .clone()
            .try_into_ed25519()
            .expect("generated keys are ed25519")
            .to_bytes()
    }

    #[test]
    fn a_peer_id_without_an_inline_ed25519_key_is_rejected_rather_than_guessed() {
        // 随机 PeerId 是 sha256 多哈希，里面没有可直接读取的公钥。
        assert!(node_id_of(PeerId::random()).is_err());
        // 反过来，32 字节总能被当成 ed25519 公钥的候选（曲线合法性在 Noise 握手时才验证），
        // 所以 `peer_id_of` 只保证编码可逆，不假装做身份认证。
        let node = NodeId::from_bytes([0xff; NodeId::LEN]);
        let peer = peer_id_of(node).expect("32 bytes encode as an ed25519 peer id");
        assert_eq!(node_id_of(peer).expect("roundtrip"), node);
    }
}
