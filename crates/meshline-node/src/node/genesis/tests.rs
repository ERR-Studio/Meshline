// SPDX-License-Identifier: GPL-3.0-or-later
//! 创世构件的单元测试：内置构件的可复算性、校验与篡改检测。
//!
//! 密钥全部由这里写明的测试种子派生，公开、可复算——这正是内置构件只能用于测试网的原因。

use super::*;
use meshline_discovery::Key;
use meshline_discovery::bootstrap::{BootstrapEntry, GENESIS_KEY_COUNT};

/// 测试网创世版本的固定签发时间（2100-01-01 UTC）。
///
/// 固定值让构件可复算：条目超过 180 天没有重签就会被剔除，所以取一个远在未来的时间，测试网构件
/// 不因为日子过去而失效。
const TESTNET_ISSUED_AT: u64 = 4_102_444_800;

/// 测试网七把种子：ASCII `A` 到 `G` 各重复到 32 字节。
///
/// 公开且刻意平凡：任何人读源码都能复算出这七把私钥。生产创世密钥不是这样得来的。
fn testnet_seeds() -> [[u8; 32]; GENESIS_KEY_COUNT] {
    let letters = *b"ABCDEFG";
    std::array::from_fn(|index| [letters[index]; 32])
}

fn rebuild() -> String {
    let keys: Vec<Key> = testnet_seeds().iter().map(Key::from_seed).collect();
    let entry = BootstrapEntry::new(
        [0x42; 32],
        vec!["/dns4/bootstrap.testnet.meshline.invalid/tcp/4001".to_string()],
        TESTNET_ISSUED_AT,
        keys[0].public(),
    )
    .expect("a testnet entry");
    let publication = Publication::new(1, [0; 32], vec![entry], TESTNET_ISSUED_AT)
        .expect("a genesis version")
        .seal(&keys.iter().collect::<Vec<_>>())
        .expect("signed by the seven test keys");
    let keys_hex: Vec<String> = keys.iter().map(|key| hex::encode(&key.public())).collect();
    format!(
        "artifact = \"meshline-testnet-genesis\"\n\
note = \"{}\"\n\
publication = \"{}\"\n\
genesis_keys = [{}]\n",
        NOTE,
        hex::encode(&publication.encode().expect("encode")),
        keys_hex
            .iter()
            .map(|key| format!("\"{key}\""))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

const NOTE: &str = "testnet only: the seven genesis keys come from the documented test seeds in crates/meshline-node/src/node/genesis.rs, so anyone with this repository can forge them. Production genesis keys await the custody decision; never treat this file as production material.";

/// 重新生成构件：`MESHLINE_WRITE_GENESIS=1 cargo test -p meshline-node regenerate -- --ignored`。
#[test]
#[ignore = "regenerates the bundled artifact; run it by hand after changing the test seeds"]
fn regenerate_the_bundled_artifact() {
    if std::env::var("MESHLINE_WRITE_GENESIS").is_ok() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/testnet-genesis.toml");
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("the assets dir");
        std::fs::write(&path, rebuild()).expect("write the artifact");
    }
}

#[test]
fn the_bundled_artifact_matches_its_documented_seeds() {
    assert_eq!(
        rebuild(),
        BUNDLED,
        "regenerate assets/testnet-genesis.toml from the documented test seeds"
    );
}

#[test]
fn the_bundled_artifact_validates_into_a_chain() {
    let artifact = artifact(None).expect("the bundled artifact loads");
    let chain = artifact.chain().expect("it validates");
    assert_eq!(chain.anchor().version(), 1);
    assert!(!chain.latest().entries().is_empty());
}

#[test]
fn a_tampered_artifact_is_refused() {
    let mut artifact: Artifact = parse(BUNDLED).expect("parse");
    let mut bytes = hex::decode(&artifact.publication).expect("hex");
    bytes[10] ^= 0xff;
    artifact.publication = hex::encode(&bytes);
    assert!(artifact.chain().is_err(), "a corrupted version is refused");
}
