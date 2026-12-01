// SPDX-License-Identifier: GPL-3.0-or-later
//! 事件驱动的等待原语。
//!
//! 三个等待都挂在 [`crate::state::Shared`] 的版本号上：状态一变就醒，等满预算就放弃。没有轮询
//! 睡眠，也没有魔法数字的时间片，因此测试不会因为机器慢而随机失败。

use std::time::Duration;

use libp2p::{Multiaddr, PeerId};

use crate::state::{Shared, is_relayed};

/// 等到与 `peer` 的连接建立。`budget` 是这次等待的硬上限。
pub(crate) async fn connected(shared: &Shared, peer: PeerId, budget: Duration) -> bool {
    wait_until(shared, budget, || shared.is_connected(peer)).await
}

/// 等到本端出现第一个监听地址。
pub(crate) async fn first_listen(shared: &Shared, budget: Duration) -> Option<Multiaddr> {
    let mut version = shared.version();
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        if let Some(addr) = shared.listens().into_iter().next() {
            return Some(addr);
        }
        match tokio::time::timeout_at(deadline, version.changed()).await {
            Ok(Ok(())) => continue,
            _ => return shared.listens().into_iter().next(),
        }
    }
}

/// 等到中继回执给出一个 circuit 外部地址（表示预留已被接受）。
pub(crate) async fn external_circuit(shared: &Shared, budget: Duration) -> Option<Multiaddr> {
    let mut version = shared.version();
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        if let Some(addr) = shared.externals().into_iter().find(&is_relayed) {
            return Some(addr);
        }
        match tokio::time::timeout_at(deadline, version.changed()).await {
            Ok(Ok(())) => continue,
            _ => return None,
        }
    }
}

async fn wait_until(shared: &Shared, budget: Duration, ready: impl Fn() -> bool) -> bool {
    if ready() {
        return true;
    }
    let mut version = shared.version();
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        if ready() {
            return true;
        }
        match tokio::time::timeout_at(deadline, version.changed()).await {
            Ok(Ok(())) => continue,
            Ok(Err(_)) => return ready(),
            Err(_) => return false,
        }
    }
}
