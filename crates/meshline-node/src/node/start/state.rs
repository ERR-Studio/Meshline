// SPDX-License-Identifier: GPL-3.0-or-later
//! 把盘上的本端状态读回来：历史、群、频道。
//!
//! 三样都落在 `data_dir` 下，都经 [`Vault`] 解封。任何一样打不开就启动失败——「历史看起来在存」
//! 比没有历史更糟。群与频道还要各自的目录：群状态是重启之后群的唯一真相，频道记录说明本端知道
//! 哪些频道（钥匙不在其中，见 `channel_store`）。

use std::path::PathBuf;

use crate::config::NodeConfig;
use crate::error::NodeError;
use crate::history::History;
use crate::node::{channel_store, group_store, groups::HeldGroup};
use crate::vault::Vault;

/// 重启之后从盘上恢复出来的东西。
pub(super) struct Restored {
    pub(super) history: History,
    pub(super) groups: Vec<HeldGroup>,
    pub(super) groups_dir: PathBuf,
    pub(super) channels: Vec<(meshline_crypto::ChannelId, channel_store::ChannelRecord)>,
    pub(super) channels_dir: PathBuf,
}

/// 打开历史目录并读回群与频道记录。
pub(super) fn restore(vault: &Vault, config: &NodeConfig) -> Result<Restored, NodeError> {
    let root = config
        .node
        .history_dir()
        .ok_or_else(|| NodeError::unsupported("the history directory", "node.data_dir"))?;
    let history = History::open(vault.clone(), root.clone())?;
    // 群状态和历史放在一起：重启之后群还在，历史才走得到。
    let groups_dir = group_store::dir_for(&root);
    let groups = group_store::load(vault, &groups_dir)?;
    // 频道同理，但记录里没有钥匙：重启之后频道在列表里，要重新订阅（或重新建）才收发得了。
    let channels_dir = channel_store::dir_for(&root);
    let channels = channel_store::load(vault, &channels_dir)?;
    Ok(Restored {
        history,
        groups,
        groups_dir,
        channels,
        channels_dir,
    })
}
