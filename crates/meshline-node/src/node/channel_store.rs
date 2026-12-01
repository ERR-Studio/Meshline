// SPDX-License-Identifier: GPL-3.0-or-later
//! 频道的落盘记录：本端知道哪些频道、它是谁的所有者、频道叫什么。
//!
//! 这里**不存频道密钥**。`meshline-crypto` 的 `Channel`/`ChannelKey` 没有序列化入口，而把一把活
//! 钥匙写进明文 `data_dir` 是另一项决定（本仓库还没有任何 at-rest 加密）。所以重启之后本端记得
//! 「有这个频道、它属于谁」，但不持有它的钥匙：
//!
//! - 订阅者重新订阅一次（`subscribe_channel`）就重新拿到钥匙；
//! - 所有者用同一个频道名再建一次频道：标识由（所有者公钥，名字）派生，所以标识与它名下的历史都
//!   还是同一条，只是钥匙换成了新的一代（记录里的纪元跟着抬高），订阅者需要重新拿一次分发信封。
//!
//! 记下来的理由和群状态一样：不记，历史日志就在盘上却没有任何路径走得到它。

use std::path::{Path, PathBuf};

use meshline_core::IdentityId;
use meshline_crypto::ChannelId;

use crate::error::NodeError;
use crate::vault::Vault;
use crate::wire::bytes::{Reader, put_bytes};

/// 版本字节：以后换编码时旧文件可以被明确拒绝。
///
/// 2 起记录带频道纪元。第 1 版的文件照读，纪元按 0 补：第 1 版的时代频道只有第 0 代。
const VERSION: u8 = 2;

/// 本端在这个频道里的位置。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChannelRole {
    /// 本端建的（所有者）。
    Owner,
    /// 本端订阅的。
    Subscriber,
}

impl ChannelRole {
    const fn tag(self) -> u8 {
        match self {
            Self::Owner => 1,
            Self::Subscriber => 2,
        }
    }

    fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            1 => Some(Self::Owner),
            2 => Some(Self::Subscriber),
            _ => None,
        }
    }
}

/// 一个频道在本端的落盘记录。
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ChannelRecord {
    /// 所有者身份。
    pub(crate) owner: IdentityId,
    /// 频道名；订阅者不知道（分发信封不带名字）。
    pub(crate) name: Option<String>,
    /// 本端是所有者还是订阅者。
    pub(crate) role: ChannelRole,
    /// 本端停在这个频道的第几代钥匙上。
    ///
    /// 所有者重建频道时纪元要接着往前推，所以它必须落盘：不记，重启后再建一次又会回到第 1 代，
    /// 而订阅者手上已经装着更高的一代，新的分发会被当成旧信封丢掉。
    pub(crate) epoch: u32,
}

/// 频道记录的目录：`data_dir` 下的 `channels/`。
#[must_use]
pub(crate) fn dir_for(history_root: &Path) -> PathBuf {
    history_root
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("channels"), |dir| dir.join("channels"))
}

/// 一个频道的记录文件路径。
#[must_use]
pub(crate) fn path_of(root: &Path, id: ChannelId) -> PathBuf {
    root.join(format!("{}.channel", crate::hex::encode(id.as_bytes())))
}

/// 把一个频道的记录写成一份文件（封盘 + 原子发布）。
///
/// # Errors
///
/// 目录建不起来或写不进去时返回错误。
pub(crate) fn save(
    vault: &Vault,
    root: &Path,
    id: ChannelId,
    record: &ChannelRecord,
) -> Result<(), NodeError> {
    let mut out = Vec::with_capacity(64);
    out.push(VERSION);
    out.push(record.role.tag());
    out.extend_from_slice(record.owner.as_bytes());
    match &record.name {
        Some(name) => put_bytes(&mut out, name.as_bytes())?,
        None => out.extend_from_slice(&0_u32.to_be_bytes()),
    }
    out.extend_from_slice(&record.epoch.to_be_bytes());
    vault.publish(&path_of(root, id), &out)?;
    Ok(())
}

/// 读回目录里全部频道记录。一个坏文件只跳过它自己：不该让节点起不来，也不该让其余频道消失。
///
/// # Errors
///
/// 目录本身读不出来时返回错误。
pub(crate) fn load(
    vault: &Vault,
    root: &Path,
) -> Result<Vec<(ChannelId, ChannelRecord)>, NodeError> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(NodeError::Io {
                what: "reading the channels directory",
                source,
            });
        }
    };
    let mut records = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path
            .extension()
            .is_none_or(|extension| extension != "channel")
        {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| crate::hex::decode(stem).ok())
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
            .map(ChannelId::from_bytes)
        else {
            continue;
        };
        match decode(vault, &path) {
            Ok(record) => records.push((id, record)),
            Err(error) => eprintln!(
                "meshline node: skipped an unreadable channel file {}: {error}",
                path.display()
            ),
        }
    }
    Ok(records)
}

fn decode(vault: &Vault, path: &Path) -> Result<ChannelRecord, NodeError> {
    let bytes = vault.read(path)?.ok_or(NodeError::Malformed {
        what: "a channel file disappeared between listing and reading it",
    })?;
    let mut reader = Reader::new(&bytes);
    let version = reader.take(1)?[0];
    if version > VERSION {
        return Err(NodeError::Malformed {
            what: "a channel file carries an unknown format version",
        });
    }
    let role = ChannelRole::from_tag(reader.take(1)?[0]).ok_or(NodeError::Malformed {
        what: "a channel file carries an unknown role",
    })?;
    let owner = IdentityId::from_bytes(reader.id()?);
    let name = match reader.u32()? as usize {
        0 => None,
        len if len <= 512 && len <= reader.remaining() => Some(
            std::str::from_utf8(reader.take(len)?)
                .map_err(|_| NodeError::Malformed {
                    what: "a channel name is not UTF-8",
                })?
                .to_owned(),
        ),
        _ => {
            return Err(NodeError::Malformed {
                what: "a channel file declares a name wider than its bytes",
            });
        }
    };
    let epoch = if version >= 2 { reader.u32()? } else { 0 };
    if reader.remaining() != 0 {
        return Err(NodeError::Malformed {
            what: "a channel file carries trailing bytes",
        });
    }
    Ok(ChannelRecord {
        owner,
        name,
        role,
        epoch,
    })
}
