// SPDX-License-Identifier: GPL-3.0-or-later
//! 进行中的 kad 查询：`QueryId` 与等待者之间的对应关系。
//!
//! 驱动循环不解析查询结果，只把事件交给这里；一次查询真正结束（`ProgressStep::last`）时才叫醒
//! 等待者。代理查询与本地查询共用这张表，因此同一个循环里可以并发进行多条查询。

use std::collections::HashMap;

use libp2p::kad::{self, ProgressStep, QueryId};
use libp2p::{Multiaddr, PeerId};
use tokio::sync::oneshot;

use super::types::{DhtError, DhtRecord, Publish};

/// 一次进行中的查询。
pub(crate) enum Pending {
    /// 取记录；已经拿到的值先存在这里，等查询真正结束时再交出去。
    Get {
        /// 键，结果里要原样带回去。
        key: [u8; 32],
        /// 等待者。
        reply: oneshot::Sender<Result<Option<DhtRecord>, DhtError>>,
        /// 已经拿到的记录字节。
        slot: Option<Vec<u8>>,
    },
    /// 存记录。
    Put(oneshot::Sender<Result<Publish, DhtError>>),
}

/// 查询表。
#[derive(Default)]
pub(crate) struct Queries {
    pending: HashMap<QueryId, Pending>,
}

impl Queries {
    /// 空表。
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 登记一条取记录查询。
    pub(crate) fn pending_get(
        &mut self,
        id: QueryId,
        key: [u8; 32],
        reply: oneshot::Sender<Result<Option<DhtRecord>, DhtError>>,
    ) {
        self.pending.insert(
            id,
            Pending::Get {
                key,
                reply,
                slot: None,
            },
        );
    }

    /// 登记一条存记录查询。
    pub(crate) fn pending_put(
        &mut self,
        id: QueryId,
        reply: oneshot::Sender<Result<Publish, DhtError>>,
    ) {
        self.pending.insert(id, Pending::Put(reply));
    }

    /// 处理一条 kad 事件。返回需要交给通道状态的（对端，地址）对端更新。
    pub(crate) fn event(&mut self, event: kad::Event) -> Option<(PeerId, Vec<Multiaddr>)> {
        match event {
            kad::Event::RoutingUpdated {
                peer, addresses, ..
            } => Some((peer, addresses.iter().cloned().collect())),
            kad::Event::OutboundQueryProgressed {
                id, result, step, ..
            } => {
                self.progress(id, result, step);
                None
            }
            _ => None,
        }
    }

    fn progress(&mut self, id: QueryId, result: kad::QueryResult, step: ProgressStep) {
        let last = step.last;
        match result {
            kad::QueryResult::GetRecord(outcome) => self.get_progress(id, outcome, last),
            kad::QueryResult::PutRecord(outcome) => {
                let Some(Pending::Put(reply)) = self.pending.remove(&id) else {
                    return;
                };
                // 没有达到法定人数不等于失败：记录已经在本地记录池里，等路由表有对端后重投。
                let answer = Ok(Publish {
                    stored: true,
                    replicated: outcome.is_ok(),
                });
                let _ = reply.send(answer);
            }
            _ => {}
        }
    }

    fn get_progress(
        &mut self,
        id: QueryId,
        outcome: Result<kad::GetRecordOk, kad::GetRecordError>,
        last: bool,
    ) {
        let Some(Pending::Get { slot, .. }) = self.pending.get_mut(&id) else {
            return;
        };
        match outcome {
            Ok(kad::GetRecordOk::FoundRecord(found)) => {
                if slot.is_none() {
                    *slot = Some(found.record.value.clone());
                }
                if last {
                    self.finish_get(id);
                }
            }
            Ok(kad::GetRecordOk::FinishedWithNoAdditionalRecord { .. }) => self.finish_get(id),
            Err(error) => {
                // 「确实没有」与「没查成」是两件事：前者交 `Ok(None)`，后者必须把错误带回去，
                // 否则调用方会把一次失败的查询当成权威结论。
                let answer = match error {
                    kad::GetRecordError::NotFound { .. } => Ok(None),
                    kad::GetRecordError::Timeout { .. } => Err(DhtError::Timeout),
                };
                if let Some(Pending::Get { reply, .. }) = self.pending.remove(&id) {
                    let _ = reply.send(answer);
                }
            }
        }
    }

    fn finish_get(&mut self, id: QueryId) {
        let Some(Pending::Get { key, reply, slot }) = self.pending.remove(&id) else {
            return;
        };
        let record = slot.map(|value| DhtRecord {
            key,
            value,
            publisher: None,
        });
        let _ = reply.send(Ok(record));
    }
}
