// SPDX-License-Identifier: GPL-3.0-or-later
//! 创世仪式：一份公开构件、一份私钥文件，以及两者各自的责任。
//!
//! 密钥是**合成**的：仪式当场随机生成、写进临时目录、测试结束随目录删除。仓库里没有任何一把真实
//! 创世私钥，也没有把它们写进夹具。

mod support;

use meshline_discovery::Key;
use meshline_discovery::bootstrap::{Chain, GenesisKeyring, Publication};
use meshline_node::ceremony;
use meshline_node::hex;
use support::Workspace;
use support::genesis::{address, keys_of, peer_at, read_public, read_secret, request, seed_of};

#[test]
fn the_ceremony_produces_a_publication_discovery_accepts() {
    let workspace = Workspace::new();
    let created = ceremony::create(&request(workspace.path(), false)).expect("the ceremony runs");
    let artifact = read_public(&created.public);
    let publication =
        Publication::decode(&hex::decode(&artifact.publication).expect("hex")).expect("decodes");
    assert_eq!(publication.version(), 1);
    assert_eq!(publication.prev_hash(), &[0_u8; 32]);
    assert_eq!(publication.entries().len(), ceremony::MIN_ENTRIES);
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

/// 锚点必须留出「加一条条目」的余地：三条条目让 1/3 预算落到一次一条，四条签名就够加第一条。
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
    assert_eq!(mode_of(&created.secret), 0o600);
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
}

/// 覆盖必须换掉整个钥匙环。
#[test]
fn a_forced_run_replaces_the_keys() {
    let workspace = Workspace::new();
    let first = ceremony::create(&request(workspace.path(), false)).expect("the first ceremony");
    let before = std::fs::read(&first.secret).expect("the secret file");
    let forced = ceremony::create(&request(workspace.path(), true)).expect("--force overwrites");
    assert_ne!(
        std::fs::read(&forced.secret).expect("the new secret file"),
        before,
        "a forced run is a new keyring"
    );
}

/// 新文件从创建那一刻起就是 0600——不是写完再 `chmod`，覆盖之后也一样。
///
/// 只在 Unix 上成立：Windows 没有 POSIX 权限位（`mode_of` 在那边是个返回 0600 的桩），仪式拿的
/// 是父目录继承下来的 ACL。这条与 `keystore/file.rs` 记的是同一笔欠账。
#[cfg(unix)]
#[test]
fn a_forced_run_leaves_the_file_at_0600() {
    let workspace = Workspace::new();
    let first = ceremony::create(&request(workspace.path(), false)).expect("the first ceremony");
    loosen(&first.secret);
    assert_eq!(mode_of(&first.secret), 0o644, "the fixture starts too open");
    let forced = ceremony::create(&request(workspace.path(), true)).expect("--force overwrites");
    assert_eq!(
        mode_of(&forced.secret),
        0o600,
        "the replacement is never readable"
    );
}

/// 参数检查先于任何写盘：地址与身份对不上、或两份输出指向同一个文件时，一个字节都不写。
#[test]
fn bad_arguments_are_refused_before_anything_is_written() {
    let workspace = Workspace::new();
    let public = workspace.path().join("genesis.toml");
    let secret = workspace.path().join("genesis.keys");
    let foreign = format!(
        "/ip4/127.0.0.1/tcp/1/p2p/{}",
        meshline_internet::identity::peer_id_of(meshline_core::NodeId::from_bytes(peer_at(9)))
            .expect("a key")
    );
    let mut args = vec![
        "--public".to_owned(),
        public.display().to_string(),
        "--secret".to_owned(),
        secret.display().to_string(),
    ];
    for index in 0..3 {
        args.push("--entry".to_owned());
        args.push(format!(
            "{}@{}",
            hex::encode(&peer_at(index)),
            address(peer_at(index))
        ));
    }
    let mut wrong = args.clone();
    wrong[7] = format!("{}@{}", hex::encode(&peer_at(0)), foreign);
    assert!(
        ceremony::cli::request(&wrong).is_err(),
        "the address names another node"
    );

    let mut same = args.clone();
    same[3] = public.display().to_string();
    assert!(
        ceremony::cli::request(&same).is_err(),
        "one path cannot be both outputs"
    );

    let mut short = args;
    short.truncate(8);
    assert!(
        ceremony::cli::request(&short).is_err(),
        "three entries are the floor"
    );
    assert!(!public.exists() && !secret.exists(), "nothing was written");
}

#[cfg(unix)]
fn mode_of(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

#[cfg(unix)]
fn loosen(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).expect("chmod");
}

#[cfg(not(unix))]
fn mode_of(_path: &std::path::Path) -> u32 {
    0o600
}
