// SPDX-License-Identifier: GPL-3.0-or-later
//! 创世仪式的测试夹具：一个合成节点、一条拨不通但身份对得上的地址，以及两份文件的读法。
//!
//! 这里没有任何真实密钥：私钥由仪式当场随机生成，写进临时目录，随目录删除。

use std::path::Path;

use meshline_core::NodeId;
use meshline_discovery::Key;
use meshline_node::ceremony::{Entry, Request};
use meshline_node::hex;
use meshline_node::node::now_ms;
use serde::Deserialize;

/// 合成节点：一把固定种子派生出的合法 ed25519 公钥。`index` 不同就得到不同节点。
pub fn peer() -> [u8; 32] {
    peer_at(0)
}

/// 第 `index` 个合成节点。
pub fn peer_at(index: u8) -> [u8; 32] {
    Key::from_seed(&[0x37 + index; 32]).public()
}

/// 一条永远拨不通、但身份完全对得上的地址：仪式只检查身份与语法，不检查可达性。
pub fn address(peer: [u8; 32]) -> String {
    let id = meshline_internet::identity::peer_id_of(NodeId::from_bytes(peer))
        .expect("the peer is an ed25519 key");
    format!("/ip4/127.0.0.1/tcp/1/p2p/{id}")
}

/// 在 `dir` 里跑一次仪式要用的输入：三个节点，各一条地址。
pub fn request(dir: &Path, force: bool) -> Request {
    Request {
        public: dir.join("genesis.toml"),
        secret: dir.join("genesis.keys"),
        entries: entries(0..3),
        issued_at: now_ms() / 1000,
        force,
    }
}

/// 由若干节点序号造出的条目。
pub fn entries(indices: impl IntoIterator<Item = u8>) -> Vec<Entry> {
    indices
        .into_iter()
        .map(|index| {
            let peer = peer_at(index);
            Entry {
                peer,
                addresses: vec![address(peer)],
            }
        })
        .collect()
}

/// 公开构件的字段。
#[derive(Deserialize)]
pub struct PublicArtifact {
    /// 创世版本的线格式（十六进制）。
    pub publication: String,
    /// 七把创世公钥。
    pub genesis_keys: Vec<String>,
}

/// 私钥文件的字段。
#[derive(Deserialize)]
pub struct SecretFile {
    /// 七把私钥的种子。
    pub seeds: Vec<String>,
}

/// 读公开构件。
pub fn read_public(path: &Path) -> PublicArtifact {
    toml::from_str(&std::fs::read_to_string(path).expect("the public artifact"))
        .expect("valid TOML")
}

/// 读私钥文件。
pub fn read_secret(path: &Path) -> SecretFile {
    toml::from_str(&std::fs::read_to_string(path).expect("the secret file")).expect("valid TOML")
}

/// 把一段十六进制解成 32 字节。
pub fn seed_of(text: &str) -> [u8; 32] {
    hex::decode(text)
        .expect("hex")
        .try_into()
        .expect("32 bytes")
}

/// 由一组种子派生钥匙。
pub fn keys_of(seeds: &[String]) -> Vec<Key> {
    seeds
        .iter()
        .map(|seed| Key::from_seed(&seed_of(seed)))
        .collect()
}
