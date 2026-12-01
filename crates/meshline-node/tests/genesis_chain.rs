// SPDX-License-Identifier: GPL-3.0-or-later
//! 版本链这一侧：创世列表留出了长大的余地，签名门槛是 4-of-7。
//!
//! 这里用的是仪式产出的真实密钥（临时目录里的合成密钥，随目录删除）与一组合成条目。

mod support;

use meshline_discovery::Key;
use meshline_discovery::bootstrap::{BootstrapEntry, Chain, GenesisKeyring, Publication};
use meshline_node::ceremony;
use meshline_node::hex;
use meshline_node::node::now_ms;
use proptest::prelude::*;
use support::Workspace;
use support::genesis::{
    address, entries, keys_of, peer, peer_at, read_public, read_secret, request, seed_of,
};

#[test]
fn the_anchor_has_room_for_the_first_new_peer() {
    let workspace = Workspace::new();
    let created = ceremony::create(&request(workspace.path(), false)).expect("the ceremony");
    let artifact = read_public(&created.public);
    let keys = keys_of(&read_secret(&created.secret).seeds);
    let keyring = GenesisKeyring::new(
        artifact
            .genesis_keys
            .iter()
            .map(|key| seed_of(key))
            .collect(),
    )
    .expect("seven keys");
    let mut chain = Chain::genesis(
        Publication::decode(&hex::decode(&artifact.publication).expect("hex")).expect("decodes"),
        keyring,
    )
    .expect("discovery accepts the genesis");

    let added = BootstrapEntry::new(
        peer_at(9),
        vec![address(peer_at(9))],
        now_ms() / 1000,
        keys[3].public(),
    )
    .expect("an entry");
    let mut file: Vec<BootstrapEntry> = chain.latest().entries().to_vec();
    file.push(added);
    let candidate = Publication::new(
        2,
        chain.latest().digest().expect("digest"),
        file,
        now_ms() / 1000,
    )
    .expect("a version")
    .seal(&keys[..4].iter().collect::<Vec<_>>())
    .expect("four signatures");
    assert!(
        matches!(
            chain.offer(candidate, now_ms() / 1000),
            Ok(meshline_discovery::bootstrap::Verdict::Accepted { .. })
        ),
        "a fourth peer must be addable by 4-of-7, or the seed list is frozen forever"
    );
}

#[test]
fn a_publication_signed_by_fewer_than_four_genesis_keys_is_rejected() {
    let workspace = Workspace::new();
    let created = ceremony::create(&request(workspace.path(), false)).expect("the ceremony");
    let keys = keys_of(&read_secret(&created.secret).seeds);
    let entry = BootstrapEntry::new(
        peer(),
        vec![address(peer())],
        now_ms() / 1000,
        keys[0].public(),
    )
    .expect("an entry");
    let publication = Publication::new(1, [0_u8; 32], vec![entry], now_ms() / 1000)
        .expect("a version")
        .seal(&keys[..3].iter().collect::<Vec<_>>())
        .expect("three signatures");
    let keyring =
        GenesisKeyring::new(keys.iter().map(|key| key.public()).collect()).expect("seven keys");
    assert!(
        Chain::genesis(publication, keyring).is_err(),
        "three of seven is below the 4-of-7 threshold"
    );
}

proptest! {
    /// 门槛只由签名数决定：七把里任意四把以上都接受，三把以下一律拒绝。
    #[test]
    fn the_threshold_is_four_of_seven_whichever_keys_sign(mask in prop::collection::vec(any::<bool>(), 7)) {
        let keys: Vec<Key> = (0..7_u8).map(|index| Key::from_seed(&[index; 32])).collect();
        let signers: Vec<&Key> = keys
            .iter()
            .zip(&mask)
            .filter_map(|(key, included)| included.then_some(key))
            .collect();
        let publication = Publication::new(1, [0_u8; 32], entries(0..3).into_iter().map(|entry| {
            BootstrapEntry::new(entry.peer, entry.addresses, 1, keys[0].public()).expect("an entry")
        }).collect(), 1)
            .expect("a version")
            .seal(&signers)
            .expect("signed");
        let keyring =
            GenesisKeyring::new(keys.iter().map(|key| key.public()).collect()).expect("seven keys");
        prop_assert_eq!(Chain::genesis(publication, keyring).is_ok(), signers.len() >= 4);
    }
}

/// 一份所有条目都过了 180 天的构件：节点照样能启动（`C-DISC-3`），但 `check-config` 必须说不行。
#[test]
fn check_config_rejects_an_artifact_whose_entries_have_expired() {
    let workspace = Workspace::new();
    let created = ceremony::create(&request(workspace.path(), false)).expect("the ceremony");
    let keys = keys_of(&read_secret(&created.secret).seeds);
    let stale_at = 1_600_000_000_u64;
    let entries = entries(0..3)
        .into_iter()
        .map(|entry| {
            BootstrapEntry::new(entry.peer, entry.addresses, stale_at, keys[0].public())
                .expect("an entry")
        })
        .collect::<Vec<_>>();
    let publication = Publication::new(1, [0_u8; 32], entries, stale_at)
        .expect("a version")
        .seal(&keys.iter().collect::<Vec<_>>())
        .expect("seven signatures");
    let path = workspace.path().join("stale.toml");
    let keys_hex = keys
        .iter()
        .map(|key| format!("\"{}\"", hex::encode(&key.public())))
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::write(
        &path,
        format!(
            "artifact = \"stale\"\nnote = \"synthetic, for the expiry check\"\npublication = \"{}\"\ngenesis_keys = [{keys_hex}]\n",
            hex::encode(&publication.encode().expect("encode"))
        ),
    )
    .expect("write the artifact");

    assert!(
        meshline_node::node::genesis::checked(Some(&path), now_ms() / 1000).is_err(),
        "an artifact with no live entry must fail the check, not print a zero count"
    );
    assert!(
        meshline_node::node::genesis::checked(Some(&created.public), now_ms() / 1000).is_ok(),
        "a fresh artifact passes"
    );
}
