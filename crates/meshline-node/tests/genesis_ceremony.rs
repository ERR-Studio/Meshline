//! 创世仪式：一份公开构件、一份私钥文件，以及两者各自的责任。
//!
//! 密钥是**合成**的：仪式当场随机生成、写进临时目录、测试结束随目录删除。仓库里没有任何一把真实
//! 创世私钥，也没有把它们写进夹具。

mod support;

use meshline_discovery::Key;
use meshline_discovery::bootstrap::{BootstrapEntry, Chain, GenesisKeyring, Publication};
use meshline_node::ceremony;
use meshline_node::hex;
use meshline_node::node::now_ms;
use proptest::prelude::*;
use support::Workspace;
use support::genesis::{address, keys_of, peer, read_public, read_secret, request, seed_of};

#[test]
fn the_ceremony_produces_a_publication_discovery_accepts() {
    let workspace = Workspace::new();
    let created = ceremony::create(&request(workspace.path(), false)).expect("the ceremony runs");
    let artifact = read_public(&created.public);
    let publication =
        Publication::decode(&hex::decode(&artifact.publication).expect("hex")).expect("decodes");
    assert_eq!(publication.version(), 1);
    assert_eq!(publication.prev_hash(), &[0_u8; 32]);
    assert_eq!(publication.entries().len(), 1);
    let keys = artifact
        .genesis_keys
        .iter()
        .map(|key| seed_of(key))
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        created
            .genesis_keys
            .iter()
            .map(|key| seed_of(key))
            .collect::<Vec<_>>()
    );
    let keyring = GenesisKeyring::new(keys).expect("seven distinct keys");
    assert_eq!(
        publication
            .valid_signers(keyring.keys())
            .expect("valid")
            .len(),
        7,
        "the ceremony signs with all seven keys, so the 4-of-7 threshold is met"
    );
    let chain = Chain::genesis(publication, keyring).expect("discovery accepts the genesis");
    assert_eq!(chain.anchor().version(), 1);
}

#[test]
fn the_secret_file_matches_the_public_keys_and_is_0600() {
    let workspace = Workspace::new();
    let created = ceremony::create(&request(workspace.path(), false)).expect("the ceremony runs");
    let secret = read_secret(&created.secret);
    assert_eq!(secret.seeds.len(), 7);
    let derived = keys_of(&secret.seeds)
        .iter()
        .map(Key::public)
        .collect::<Vec<_>>();
    let published = read_public(&created.public)
        .genesis_keys
        .iter()
        .map(|key| seed_of(key))
        .collect::<Vec<_>>();
    assert_eq!(
        derived, published,
        "the two files describe the same seven keys"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&created.secret)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "readable by its owner only");
    }
}

#[test]
fn the_ceremony_refuses_to_overwrite_a_secret_file_without_the_flag() {
    let workspace = Workspace::new();
    let first = ceremony::create(&request(workspace.path(), false)).expect("the first ceremony");
    let before = std::fs::read(&first.secret).expect("the secret file");
    let error = ceremony::create(&request(workspace.path(), false)).expect_err("refused");
    assert!(matches!(
        error,
        ceremony::CeremonyError::SecretExists { .. }
    ));
    assert_eq!(
        std::fs::read(&first.secret).expect("untouched"),
        before,
        "nothing was written"
    );
    let forced = ceremony::create(&request(workspace.path(), true)).expect("--force overwrites");
    assert_ne!(
        std::fs::read(&forced.secret).expect("the new secret file"),
        before,
        "a forced run is a new keyring"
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

/// 仪式的输入先过一遍参数检查：地址与身份对不上时不写任何东西。
#[test]
fn an_address_that_names_another_node_is_refused_before_anything_is_written() {
    let workspace = Workspace::new();
    let mut wrong = request(workspace.path(), false);
    wrong.addresses = vec![format!(
        "/ip4/127.0.0.1/tcp/1/p2p/{}",
        meshline_internet::identity::peer_id_of(meshline_core::NodeId::from_bytes(
            Key::from_seed(&[0x11; 32]).public()
        ))
        .expect("a key")
    )];
    let args = [
        "--public",
        wrong.public.to_str().expect("utf8"),
        "--secret",
        wrong.secret.to_str().expect("utf8"),
        "--peer",
        &hex::encode(&wrong.peer),
        "--address",
        &wrong.addresses[0],
    ]
    .map(std::string::ToString::to_string);
    assert!(
        ceremony::cli::request(&args).is_err(),
        "the address must end in the peer's own /p2p/"
    );
    assert!(!wrong.public.exists(), "nothing was written");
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
        let entry = BootstrapEntry::new(peer(), vec![address(peer())], 1, keys[0].public())
            .expect("an entry");
        let publication = Publication::new(1, [0_u8; 32], vec![entry], 1)
            .expect("a version")
            .seal(&signers)
            .expect("signed");
        let keyring =
            GenesisKeyring::new(keys.iter().map(|key| key.public()).collect()).expect("seven keys");
        prop_assert_eq!(Chain::genesis(publication, keyring).is_ok(), signers.len() >= 4);
    }
}
