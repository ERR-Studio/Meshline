// SPDX-License-Identifier: GPL-3.0-or-later
//! 两份输出路径：不能是同一个文件，也不能是一个指向另一份材料的链接。

mod support;

use meshline_node::ceremony;
use meshline_node::hex;
use support::Workspace;
use support::genesis::{address, peer_at, request};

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

/// 公开构件的落点是一个指向私钥文件的符号链接时，拒绝而不是跟着链接走。
#[cfg(unix)]
#[test]
fn a_symlinked_output_is_refused() {
    let workspace = Workspace::new();
    let first = ceremony::create(&request(workspace.path(), false)).expect("the first ceremony");
    let before = std::fs::read(&first.secret).expect("the secret file");
    let link = workspace.path().join("artifact-link.toml");
    std::os::unix::fs::symlink(&first.secret, &link).expect("symlink");
    let mut request = request(workspace.path(), true);
    request.public = link;
    let error = ceremony::create(&request).expect_err("refused");
    assert!(matches!(error, ceremony::CeremonyError::Symlink { .. }));
    assert_eq!(
        std::fs::read(&first.secret).expect("untouched"),
        before,
        "the secret file still holds the ceremony's keys"
    );
}

/// 两个路径是同一个 inode 上的硬链接时，`--public` 的写入会落在私钥文件上。
///
/// `canonicalize` 解不开硬链接，所以这一条靠文件系统自己答：拒绝，并且私钥文件一个字节都不动。
#[cfg(unix)]
#[test]
fn a_hard_linked_output_is_refused() {
    let workspace = Workspace::new();
    let first = ceremony::create(&request(workspace.path(), false)).expect("the first ceremony");
    let before = std::fs::read(&first.secret).expect("the secret file");
    let alias = workspace.path().join("artifact.toml");
    std::fs::hard_link(&first.secret, &alias).expect("hard link");
    let mut request = request(workspace.path(), true);
    request.public = alias;
    let error = ceremony::create(&request).expect_err("refused");
    assert!(matches!(
        error,
        ceremony::CeremonyError::SameDestination { .. }
    ));
    assert_eq!(
        std::fs::read(&first.secret).expect("untouched"),
        before,
        "the shared inode still holds the ceremony's keys"
    );
}

/// `--public` 指向一个目录时，仪式必须在私钥落盘之前就失败——否则盘上会留下一份报告失败、密钥却
/// 已经在里面的材料，而私钥文件里没有 bootstrap 条目，重建不出那份构件。
#[test]
fn a_directory_destination_fails_before_the_secret_is_written() {
    let workspace = Workspace::new();
    let directory = workspace.path().join("out");
    std::fs::create_dir_all(&directory).expect("a directory");
    let mut request = request(workspace.path(), false);
    request.public = directory;
    let error = ceremony::create(&request).expect_err("refused");
    assert!(matches!(
        error,
        ceremony::CeremonyError::DestinationDirectory { .. }
    ));
    assert!(
        !request.secret.exists(),
        "no keyring is left behind when the artifact cannot be written"
    );
}

/// 一份只读的既有构件不会被安静换掉：`rename` 只看目录权限，所以这里显式拒绝。
#[cfg(unix)]
#[test]
fn a_read_only_artifact_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let workspace = Workspace::new();
    let artifact = workspace.path().join("genesis.toml");
    std::fs::write(&artifact, "left by the operator").expect("write");
    std::fs::set_permissions(&artifact, std::fs::Permissions::from_mode(0o444)).expect("chmod");
    let mut request = request(workspace.path(), false);
    request.public = artifact.clone();
    let error = ceremony::create(&request).expect_err("refused");
    assert!(matches!(error, ceremony::CeremonyError::ReadOnly { .. }));
    assert_eq!(
        std::fs::read_to_string(&artifact).expect("untouched"),
        "left by the operator"
    );
    assert!(
        !request.secret.exists(),
        "no keyring is written for a refused run"
    );
}
