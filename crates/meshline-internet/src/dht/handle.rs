// SPDX-License-Identifier: GPL-3.0-or-later
//! DHT 句柄：装配层与发现引擎唯一接触到的 DHT 面。
//!
//! 键是 32 字节不透明键，值是签名后的记录字节。句柄不知道记录里有几个字段，也不解析它们：
//! 语义在 `meshline-discovery`。所有调用都带显式预算，没有无限等待的入口。

use std::sync::Arc;
use std::time::Duration;

use libp2p_stream::Control;
use meshline_core::NodeId;
use tokio::sync::{mpsc, oneshot};

use super::types::{DhtCommand, DhtError, DhtRecord, Publish, RoutingView, peer_node};
use crate::state::Shared;

/// DHT 句柄，可克隆。
#[derive(Clone)]
pub struct DhtHandle {
    pub(crate) commands: mpsc::UnboundedSender<DhtCommand>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) control: Control,
}

impl DhtHandle {
    pub(crate) fn new(
        commands: mpsc::UnboundedSender<DhtCommand>,
        shared: Arc<Shared>,
        control: Control,
    ) -> Self {
        Self {
            commands,
            shared,
            control,
        }
    }

    /// 本端节点标识。
    #[must_use]
    pub fn local_node(&self) -> NodeId {
        self.shared.local_node()
    }

    /// 当前与路由表内对端的连接数。
    #[must_use]
    pub fn connected_peers(&self) -> Vec<NodeId> {
        self.shared
            .connected()
            .into_iter()
            .filter_map(peer_node)
            .collect()
    }

    /// 发起一次 bootstrap 查询，返回发起前路由表里的对端数。
    ///
    /// # Errors
    ///
    /// 驱动循环已结束、预算用完，或路由表里没有任何对端时返回错误。
    pub async fn bootstrap(&self, budget: Duration) -> Result<usize, DhtError> {
        let (reply, answer) = oneshot::channel();
        self.send(DhtCommand::Bootstrap { reply })?;
        await_reply(answer, budget).await
    }

    /// 保存一条记录。
    ///
    /// # Errors
    ///
    /// 驱动循环已结束、预算用完，或本地记录池拒绝了这条记录时返回错误。没有可达对端不是错误：
    /// 结果是 [`Publish::replicated`] 为假。
    pub async fn put(
        &self,
        key: [u8; 32],
        value: Vec<u8>,
        ttl: Duration,
        budget: Duration,
    ) -> Result<Publish, DhtError> {
        let (reply, answer) = oneshot::channel();
        self.send(DhtCommand::Put {
            key,
            value,
            ttl,
            reply,
        })?;
        await_reply(answer, budget).await
    }

    /// 查询一条记录。
    ///
    /// # Errors
    ///
    /// 驱动循环已结束或预算用完时返回错误。确定不存在返回 `Ok(None)`。
    pub async fn get(
        &self,
        key: [u8; 32],
        budget: Duration,
    ) -> Result<Option<DhtRecord>, DhtError> {
        let (reply, answer) = oneshot::channel();
        self.send(DhtCommand::Get { key, reply })?;
        await_reply(answer, budget).await
    }

    /// 只查本地记录池。
    ///
    /// # Errors
    ///
    /// 驱动循环已结束或预算用完时返回错误。
    pub async fn local(
        &self,
        key: [u8; 32],
        budget: Duration,
    ) -> Result<Option<DhtRecord>, DhtError> {
        let (reply, answer) = oneshot::channel();
        self.send(DhtCommand::Local { key, reply })?;
        match tokio::time::timeout(budget, answer).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(_)) => Err(DhtError::Closed),
            Err(_) => Err(DhtError::Timeout),
        }
    }

    /// 读路由表里的对端与它们的地址。
    ///
    /// 发现引擎用它把「已经认识的对端」记进本地名册：bootstrap 全部不可达时，这份名册是入网的
    /// 唯一入口（ADR-0012 第 3 节）。
    ///
    /// # Errors
    ///
    /// 驱动循环已结束或预算用完时返回错误。
    pub async fn known_peers(
        &self,
        budget: Duration,
    ) -> Result<Vec<(NodeId, Vec<String>)>, DhtError> {
        let (reply, answer) = oneshot::channel();
        self.send(DhtCommand::Peers { reply })?;
        match tokio::time::timeout(budget, answer).await {
            Ok(Ok(peers)) => Ok(peers),
            Ok(Err(_)) => Err(DhtError::Closed),
            Err(_) => Err(DhtError::Timeout),
        }
    }

    /// 安装入站记录的准入判断。没装时服务端什么入站记录都不存。
    pub fn set_admission(&self, admission: std::sync::Arc<dyn super::types::Admission>) {
        let _ = self.commands.send(DhtCommand::Admission(admission));
    }

    /// 读路由表快照。
    ///
    /// # Errors
    ///
    /// 驱动循环已结束或预算用完时返回错误。
    pub async fn view(&self, budget: Duration) -> Result<RoutingView, DhtError> {
        let (reply, answer) = oneshot::channel();
        self.send(DhtCommand::View { reply })?;
        match tokio::time::timeout(budget, answer).await {
            Ok(Ok(view)) => Ok(view),
            Ok(Err(_)) => Err(DhtError::Closed),
            Err(_) => Err(DhtError::Timeout),
        }
    }

    fn send(&self, command: DhtCommand) -> Result<(), DhtError> {
        self.commands.send(command).map_err(|_| DhtError::Closed)
    }
}

async fn await_reply<T>(
    answer: oneshot::Receiver<Result<T, DhtError>>,
    budget: Duration,
) -> Result<T, DhtError> {
    match tokio::time::timeout(budget, answer).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(DhtError::Closed),
        Err(_) => Err(DhtError::Timeout),
    }
}
