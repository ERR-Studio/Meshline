// SPDX-License-Identifier: GPL-3.0-or-later
//! 群状态的落盘：群名、群主、版本与群主签发过的全部记录，一个群一个文件。
//!
//! 落盘的理由很直接：群记录是群的唯一真相，而它们在内存里的话，进程一重启，群就从界面上消失了——
//! 历史日志还在盘上，却没有任何路径再走得到它。所以群状态与历史放在一起（`data_dir` 下），落盘
//! 走同一条原子发布路径（临时名 → fsync → rename → fsync 目录）。
//!
//! 这里**不存发送链**。发送链是每一端自己的密钥材料，重启之后重新生成一条更高纪元的链并分发给成员
//! 即可（`SenderKey::generate` + `share_chain`），把旧链写进盘反而会让一次备份带走一把该换的钥匙。
//!
//! Channel 的密钥不在这一层：它由 `meshline-crypto` 的 `Channel` 持有，且没有序列化入口，所以频道
//! 会话目前活不过重启——这一条写在 PR 的未做项里，需要 crypto 侧先定下「频道密钥如何落盘」。

use std::path::{Path, PathBuf};

use meshline_crypto::{GroupId, IdentityPublic};
use meshline_message::{Group, GroupRecord};

use crate::error::NodeError;
use crate::node::groups::HeldGroup;
use crate::wire::bytes::{Reader, put_bytes};

/// 版本字节：以后换编码时旧文件可以被明确拒绝，而不是猜。
const VERSION: u8 = 1;

/// 一个文件最多接受多少条记录。群管理是低频动作，超过它说明文件坏了或有人在构造。
const MAX_RECORDS: usize = 4_096;

/// 群的落盘目录：`data_dir` 下的 `groups/`。
#[must_use]
pub fn dir_for(history_root: &Path) -> PathBuf {
    history_root
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("groups"), |dir| dir.join("groups"))
}

/// 把一个群写成一份文件。
///
/// # Errors
///
/// 目录建不起来、写不进去、fsync 或 rename 失败时返回错误。
pub fn save(root: &Path, held: &HeldGroup) -> Result<(), NodeError> {
    let mut out = Vec::with_capacity(128 + held.records.len() * 160);
    out.push(VERSION);
    put_bytes(&mut out, held.anchor.as_bytes())?;
    out.extend_from_slice(&held.owner.to_bytes());
    out.extend_from_slice(&held.group.revision().to_be_bytes());
    out.extend_from_slice(&held.epoch.to_be_bytes());
    out.extend_from_slice(&(held.records.len() as u32).to_be_bytes());
    for record in &held.records {
        put_bytes(&mut out, &record.to_bytes())?;
    }
    write(root, held.group.id(), &out)
}

/// 读回目录里全部群。
///
/// 一个文件坏了就跳过它并留下记录：一个坏的群文件不该让整个节点起不来，也不该让其余的群一起消失。
///
/// # Errors
///
/// 目录本身读不出来时返回错误。
pub fn load(root: &Path) -> Result<Vec<HeldGroup>, NodeError> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(NodeError::Io {
                what: "reading the groups directory",
                source,
            });
        }
    };
    let mut groups = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path
            .extension()
            .is_none_or(|extension| extension != "group")
        {
            continue;
        }
        match decode(&path) {
            Ok(held) => groups.push(held),
            Err(error) => eprintln!(
                "meshline node: skipped an unreadable group file {}: {error}",
                path.display()
            ),
        }
    }
    Ok(groups)
}

/// 一个群的文件路径。
#[must_use]
pub fn path_of(root: &Path, id: GroupId) -> PathBuf {
    root.join(format!("{}.group", crate::hex::encode(id.as_bytes())))
}

fn decode(path: &Path) -> Result<HeldGroup, NodeError> {
    let bytes = std::fs::read(path).map_err(|source| NodeError::Io {
        what: "reading a group file",
        source,
    })?;
    let mut reader = Reader::new(&bytes);
    let mut version = [0_u8; 1];
    version.copy_from_slice(reader.take(1)?);
    if version[0] != VERSION {
        return Err(NodeError::Malformed {
            what: "a group file carries an unknown format version",
        });
    }
    let anchor = std::str::from_utf8(reader.bytes()?)
        .map_err(|_| NodeError::Malformed {
            what: "a group name is not UTF-8",
        })?
        .to_owned();
    let owner = IdentityPublic::from_bytes(reader.id()?).map_err(NodeError::Crypto)?;
    let mut revision = [0_u8; 8];
    revision.copy_from_slice(reader.take(8)?);
    let revision = u64::from_be_bytes(revision);
    // 链本身不落盘，纪元落盘：下一次启动要发一条**更大**纪元的新链。同号的链在成员那边是「旧的」，
    // 会被静默丢掉——两次重启都发纪元 1，第二次起成员就再也读不到这个群的消息。
    let mut epoch = [0_u8; 4];
    epoch.copy_from_slice(reader.take(4)?);
    let epoch = u32::from_be_bytes(epoch).saturating_add(1);
    let count = reader.u32()? as usize;
    if count > MAX_RECORDS || count.saturating_mul(4) > reader.remaining() {
        return Err(NodeError::Malformed {
            what: "a group file declares more records than it carries",
        });
    }
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        records.push(GroupRecord::from_bytes(reader.bytes()?)?);
    }
    if reader.remaining() != 0 {
        return Err(NodeError::Malformed {
            what: "a group file carries trailing bytes",
        });
    }
    let group = Group::replay(&owner, &anchor, &records)?;
    if group.revision() != revision || group.id() != GroupId::derive(&owner, &anchor) {
        return Err(NodeError::Malformed {
            what: "a group file does not replay to the revision it declares",
        });
    }
    // 发送链不落盘：重启之后重新生成一条更高纪元的链，由 `share_chain` 分发给成员。
    let key = meshline_crypto::SenderKey::generate(group.id(), epoch)?;
    Ok(HeldGroup {
        group,
        owner,
        anchor,
        records,
        key: Some(key),
        epoch,
    })
}

fn write(root: &Path, id: GroupId, bytes: &[u8]) -> Result<(), NodeError> {
    std::fs::create_dir_all(root).map_err(|source| NodeError::Io {
        what: "creating the groups directory",
        source,
    })?;
    let path = path_of(root, id);
    let temp = root.join(format!(".{}.group.tmp", std::process::id()));
    let published = std::fs::File::create(&temp)
        .and_then(|mut file| {
            use std::io::Write;
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, &path));
    match published {
        // 与历史、状态文件同一条路径：Unix 上是真的 fsync 目录，非 Unix 上是空操作（见 `fs_sync`）。
        //
        // 这条空操作在这里有一个具体的后果，写在 `docs/PROJECT-CONSTRAINTS.md` 的 B15：Windows 上断电
        // 可能让群文件退回上一个纪元，重启的节点于是重新发一个成员已经见过的纪元，成员按规则丢弃它，
        // 这个群在成员那边就悄悄不再接受新链。B15 还写了唯一可能的缓解（`MoveFileExW` 的
        // `MOVEFILE_WRITE_THROUGH`）以及为什么它还没做：本仓库禁止 `unsafe`（B11）。群文件没有对外
        // 的持久性声明可撤回，所以那里只能从根上守住；分片那边则按 B15 在 Windows 上签
        // `durable: false`（`FileShardStore::survives_power_loss`）。
        Ok(()) => crate::fs_sync::sync_dir(root).map_err(|source| NodeError::Io {
            what: "syncing the groups directory",
            source,
        }),
        Err(source) => {
            let _ = std::fs::remove_file(&temp);
            Err(NodeError::Io {
                what: "writing a group file",
                source,
            })
        }
    }
}
