// SPDX-License-Identifier: GPL-3.0-or-later
//! 驱动循环里的 DHT 分支：命令转发、kad 事件落地、一跳代理查询的应答。
//!
//! 应答代理查询的任务是独立 spawn 的：它把一次查询的等待交给 [`DhtCommand`] 通道，自己只负责
//! 读写那条流，因此一条慢流不会卡住整个 swarm。

use std::time::Duration;

use libp2p::Multiaddr;
use libp2p::swarm::Stream;
use tokio::sync::{mpsc, oneshot};

use crate::dht::{DhtCommand, proxy};
use crate::driver::Driver;

/// 代理查询的应答预算：查询超时之后必须给出答复，不能把请求方的流晾在那里。
const ANSWER_BUDGET: Duration = Duration::from_secs(60);

impl Driver {
    /// 执行一条 DHT 命令。
    pub(crate) fn dht_command(&mut self, command: DhtCommand) {
        let kad = &mut self.swarm.behaviour_mut().kad;
        self.dht.command(command, kad);
    }

    /// 记住一个对端的地址，并把它们交给路由表。
    ///
    /// libp2p 的 Kademlia 不会自己把「连进来的对端」放进路由表：它只知道我们显式告诉它的地址。
    /// identify 给出对端的监听地址之后，这里同时更新通道状态与路由表，于是被动接入的节点也能被
    /// 别人发现，而不是只能发现别人。
    pub(crate) fn note_peer_addresses(
        &mut self,
        peer: libp2p::PeerId,
        mut addresses: Vec<Multiaddr>,
    ) {
        self.shared.learn_addrs(peer, addresses.clone());
        let kad = &mut self.swarm.behaviour_mut().kad;
        for address in addresses.drain(..) {
            kad.add_address(&peer, address);
        }
    }

    /// 把一条 kad 事件交给等待者与准入判断，并把新学到的对端地址交给通道状态。
    pub(crate) fn dht_event(&mut self, event: libp2p::kad::Event) {
        let kad = &mut self.swarm.behaviour_mut().kad;
        if let Some((peer, addresses)) = self.dht.event(event, kad) {
            self.shared.learn_addrs(peer, addresses);
        }
    }

    /// 处理一条入站的代理查询流。
    pub(crate) fn on_lookup(&self, stream: Stream) {
        let commands = self.dht_sender.clone();
        tokio::spawn(async move { answer(commands, stream).await });
    }
}

/// 读一个键，用自己的身份查一次 DHT，把记录字节原样回写。
///
/// 本端在这条路径上是**代理者**：对最终解析记录的节点来说，这次查询来自本端，而不是请求方。
async fn answer(commands: mpsc::UnboundedSender<DhtCommand>, mut stream: Stream) {
    let Some(key) = proxy::read_request(&mut stream).await else {
        return;
    };
    let (reply, pending) = oneshot::channel();
    if commands.send(DhtCommand::Get { key, reply }).is_err() {
        return;
    }
    let found = match tokio::time::timeout(ANSWER_BUDGET, pending).await {
        Ok(Ok(Ok(record))) => Ok(record.map(|record| record.value)),
        // 代理自己的查询失败必须如实回报：回成「没有这条记录」会让请求方放弃换代理与直查。
        _ => Err(()),
    };
    let reply = match &found {
        Ok(Some(value)) => proxy::Reply::Found(value),
        Ok(None) => proxy::Reply::Miss,
        Err(()) => proxy::Reply::Failed,
    };
    proxy::write_reply(&mut stream, reply).await;
}
