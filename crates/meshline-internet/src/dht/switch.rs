// SPDX-License-Identifier: GPL-3.0-or-later
//! 把 DHT 命令翻译成 Kademlia 调用，把 kad 事件翻译回等待者。
//!
//! 驱动循环只调用这两个入口：`command` 执行一条命令，`event` 落一条事件。查询本身的进度由
//! [`crate::dht::queries::Queries`] 记录，因此驱动循环永远不会被一条查询挡住。

use std::time::{Duration, Instant};

use libp2p::kad::{self, Quorum, Record, RecordKey, store::MemoryStore, store::RecordStore};
use libp2p::{Multiaddr, PeerId, multiaddr::Protocol};

use std::sync::Arc;

use super::queries::Queries;
use super::types::{Admission, DhtCommand, DhtError, DhtRecord, RoutingView};
use crate::identity::node_id_of;

/// kad 事件与命令的适配器。
pub(crate) struct DhtSwitch {
    queries: Queries,
    admission: Option<Arc<dyn Admission>>,
}

impl DhtSwitch {
    pub(crate) fn new() -> Self {
        Self {
            queries: Queries::new(),
            admission: None,
        }
    }

    /// 执行一条命令。
    pub(crate) fn command(&mut self, command: DhtCommand, kad: &mut kad::Behaviour<MemoryStore>) {
        match command {
            DhtCommand::Add(addresses) => add_addresses(kad, addresses),
            DhtCommand::Bootstrap { reply } => {
                let known = routing_view(kad).peers;
                let result = match kad.bootstrap() {
                    Ok(_) => Ok(known),
                    Err(_) => Err(DhtError::NoPeers),
                };
                let _ = reply.send(result);
            }
            DhtCommand::Put {
                key,
                value,
                ttl,
                reply,
            } => self.put(kad, key, value, ttl, reply),
            DhtCommand::Get { key, reply } => {
                let id = kad.get_record(RecordKey::new(&key));
                self.queries.pending_get(id, key, reply);
            }
            DhtCommand::Local { key, reply } => {
                let local = kad
                    .store_mut()
                    .get(&RecordKey::new(&key))
                    .map(|record| DhtRecord {
                        key,
                        value: record.value.clone(),
                        publisher: record.publisher.and_then(|peer| node_id_of(peer).ok()),
                    });
                let _ = reply.send(local);
            }
            DhtCommand::Admission(policy) => self.admission = Some(policy),
            DhtCommand::Peers { reply } => {
                let _ = reply.send(known_peers(kad));
            }
            DhtCommand::View { reply } => {
                let _ = reply.send(routing_view(kad));
            }
        }
    }

    /// 处理一条 kad 事件。返回需要交给通道状态的（对端，地址）更新。
    pub(crate) fn event(
        &mut self,
        event: kad::Event,
        kad: &mut kad::Behaviour<MemoryStore>,
    ) -> Option<(PeerId, Vec<Multiaddr>)> {
        // 记录过滤开着：入站 PUT 只有在准入判断点头之后才进本地记录池。
        if let kad::Event::InboundRequest {
            request:
                kad::InboundRequest::PutRecord {
                    record: Some(record),
                    ..
                },
        } = event
        {
            let key: [u8; 32] = record
                .key
                .as_ref()
                .try_into()
                .expect("a Kademlia key is a fixed-width byte string");
            let admitted = self
                .admission
                .as_ref()
                .is_some_and(|admission| admission.admit(&key, &record.value));
            if admitted {
                let _ = kad.store_mut().put(record);
            }
            return None;
        }
        self.queries.event(event)
    }

    fn put(
        &mut self,
        kad: &mut kad::Behaviour<MemoryStore>,
        key: [u8; 32],
        value: Vec<u8>,
        ttl: Duration,
        reply: tokio::sync::oneshot::Sender<Result<super::types::Publish, DhtError>>,
    ) {
        let mut record = Record::new(RecordKey::new(&key), value);
        record.expires = Some(Instant::now() + ttl);
        // `put_record` 自己写入本地记录池并带上本端发布者；失败表示记录超过了池的限制。
        let id = match kad.put_record(record, Quorum::All) {
            Ok(id) => id,
            Err(_) => {
                let _ = reply.send(Err(DhtError::Refused {
                    reason: "the record exceeds the local store limits",
                }));
                return;
            }
        };
        self.queries.pending_put(id, reply);
    }
}

fn add_addresses(kad: &mut kad::Behaviour<MemoryStore>, addresses: Vec<Multiaddr>) {
    for address in addresses {
        if let Some(peer) = terminal_peer(&address) {
            kad.add_address(&peer, address);
        }
    }
}

/// 一个多地址指向的**目的地**身份：最后那个 `/p2p/`。
///
/// 电路地址形如 `/ip4/…/p2p/<relay>/p2p-circuit/p2p/<destination>`，第一个 `/p2p/` 是中继而不是
/// 目的地。把中继的身份当成目的地登记，会让「经电路地址发现某个对端」永远登记错人。
pub(crate) fn terminal_peer(address: &Multiaddr) -> Option<PeerId> {
    let mut peer = None;
    for protocol in address.iter() {
        if let Protocol::P2p(found) = protocol {
            peer = Some(found);
        }
    }
    peer
}

fn known_peers(kad: &mut kad::Behaviour<MemoryStore>) -> Vec<(meshline_core::NodeId, Vec<String>)> {
    let mut peers = Vec::new();
    for bucket in kad.kbuckets() {
        for entry in bucket.iter() {
            let Some(node) = node_id_of(*entry.node.key.preimage()).ok() else {
                continue;
            };
            let addresses = entry.node.value.iter().map(ToString::to_string).collect();
            peers.push((node, addresses));
        }
    }
    peers
}

fn routing_view(kad: &mut kad::Behaviour<MemoryStore>) -> RoutingView {
    let mut buckets = 0;
    let mut peers = 0;
    for bucket in kad.kbuckets() {
        buckets += 1;
        peers += bucket.num_entries();
    }
    RoutingView { buckets, peers }
}
