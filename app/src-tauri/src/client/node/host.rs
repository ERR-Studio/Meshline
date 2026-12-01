//! 承载一个真的 `meshline_node::Node` 的宿主：自己的运行时、一次懒启动、一份本端记录、一条事件流。
//!
//! 四件事只在这里发生：
//! - **启动**：第一次有人要数据时才起节点。起不来就把失败记下来，之后每一次调用都返回同一条原因，
//!   而不是先返回空列表让人以为「没有会话」。
//! - **运行时**：外壳的命令跑在 Tauri 的阻塞线程池里，这里因此自带一个多线程运行时并 `block_on`；
//!   节点要求自己在运行时上下文里启动（服务循环是 `tokio::spawn` 出去的）。
//! - **记录**：发出去与收进来的消息都落在 [`Transcript`] 里。
//! - **事件**：节点推来的消息由 [`super::pump`] 接住，记进记录并转给外壳的 sink。

use std::sync::{Arc, Mutex};

use meshline_core::IdentityId;
use meshline_node::Node;
use meshline_node::contacts::{Contact, ContactBook};
use meshline_node::node::now_ms;
use tokio::runtime::Runtime;
use tokio::sync::Mutex as AsyncMutex;

use super::config::NodeProfile;
use super::pump::{self, UiEvent};
use super::transcript::Transcript;
use crate::client::errors::ClientApiError;

/// 外壳拿一条事件去干什么（推给窗口）。测试里可以是「什么都不做」。
pub(super) type Sink = Arc<dyn Fn(UiEvent) + Send + Sync>;

/// 节点的启动结果：要么是一个节点，要么是那条起不来的原因。
#[derive(Default)]
struct StartState {
    node: Option<Arc<Node>>,
    failure: Option<ClientApiError>,
}

/// 节点宿主。
pub(super) struct NodeHost {
    profile: Result<NodeProfile, ClientApiError>,
    runtime: Result<Runtime, String>,
    start: Mutex<StartState>,
    /// 让并发的第一次调用只起一个节点。
    start_lock: AsyncMutex<()>,
    transcript: Arc<Mutex<Transcript>>,
    /// 已经建立过会话、可以直接发消息的对端。握手失败时这里会被清掉，下一次重新握手。
    sessions: Mutex<Vec<IdentityId>>,
    /// 事件推给谁。没有 sink 时事件只落进记录。
    sink: Mutex<Option<Sink>>,
}

impl NodeHost {
    /// 按一份（可能失败的）配置建宿主。
    pub(super) fn new(profile: Result<NodeProfile, ClientApiError>) -> Self {
        let runtime = Runtime::new().map_err(|error| format!("无法建立节点运行时：{error}"));
        Self {
            profile,
            runtime,
            start: Mutex::new(StartState::default()),
            start_lock: AsyncMutex::new(()),
            transcript: Arc::new(Mutex::new(Transcript::default())),
            sessions: Mutex::new(Vec::new()),
            sink: Mutex::new(None),
        }
    }

    /// 接上事件的去处。节点启动之前接上，启动之后才有事件。
    pub(super) fn set_sink(&self, sink: Sink) {
        if let Ok(mut slot) = self.sink.lock() {
            *slot = Some(sink);
        }
    }

    /// 把一条事件交给外壳。
    pub(super) fn emit(&self, event: UiEvent) {
        let sink = self.sink.lock().ok().and_then(|slot| slot.clone());
        if let Some(sink) = sink {
            sink(event);
        }
    }

    /// 解析好的配置。
    pub(super) fn profile(&self) -> Result<&NodeProfile, ClientApiError> {
        self.profile.as_ref().map_err(Clone::clone)
    }

    /// 在宿主自己的运行时上跑一段活。不要在它里面再调 `run`。
    pub(super) fn run<T, F>(&self, work: F) -> Result<T, ClientApiError>
    where
        F: std::future::Future<Output = Result<T, ClientApiError>>,
    {
        let runtime = self
            .runtime
            .as_ref()
            .map_err(|reason| ClientApiError::internal("startup", reason.clone()))?;
        runtime.block_on(work)
    }

    /// 起节点（只起一次），并接上事件流。失败之后原样返回同一条原因。
    pub(super) async fn ensure_node(self: &Arc<Self>) -> Result<Arc<Node>, ClientApiError> {
        if let Some(node) = self.recorded_node() {
            return Ok(node);
        }
        if let Some(failure) = self.recorded_failure() {
            return Err(failure);
        }
        let _guard = self.start_lock.lock().await;
        if let Some(node) = self.recorded_node() {
            return Ok(node);
        }
        if let Some(failure) = self.recorded_failure() {
            return Err(failure);
        }
        let path = self.profile()?.config_path()?.to_path_buf();
        match Node::start(&path).await {
            Ok(node) => {
                if let Ok(mut state) = self.start.lock() {
                    state.node = Some(Arc::clone(&node));
                }
                pump::spawn(&node, Arc::clone(self));
                Ok(node)
            }
            Err(error) => {
                let failure = super::error::start_failure(&error);
                if let Ok(mut state) = self.start.lock() {
                    state.failure = Some(failure.clone());
                }
                Err(failure)
            }
        }
    }

    /// 起节点，但把失败咽下来（启动画面要的是「在不在跑」和原因，不是一次失败）。
    pub(super) fn attempt(self: &Arc<Self>) -> Option<Arc<Node>> {
        self.run(Self::ensure_node(self)).ok()
    }

    /// 起节点并按被拒绝的操作名返回同一条原因。
    pub(super) fn node_for(self: &Arc<Self>, operation: &str) -> Result<Arc<Node>, ClientApiError> {
        self.run(Self::ensure_node(self))
            .map_err(|failure| ClientApiError {
                operation: operation.to_owned(),
                ..failure
            })
    }

    /// 已经记下的启动失败。
    pub(super) fn failure(&self) -> Option<ClientApiError> {
        self.recorded_failure()
    }

    /// 本端的联系人簿。读的是节点自己的解析器与同一个文件，不是另抄一份。
    pub(super) fn contacts(&self, operation: &str) -> Result<Vec<Contact>, ClientApiError> {
        let path = self.profile()?.contacts_path();
        ContactBook::load(path, now_ms())
            .map(|book| book.contacts().to_vec())
            .map_err(|error| ClientApiError::internal(operation, error.to_string()))
    }

    /// 本端记录。
    pub(super) fn transcript(&self) -> &Arc<Mutex<Transcript>> {
        &self.transcript
    }

    /// 是否与这个对端建立过会话。
    pub(super) fn has_session(&self, peer: IdentityId) -> bool {
        self.sessions
            .lock()
            .map(|peers| peers.contains(&peer))
            .unwrap_or(false)
    }

    /// 记下「这个对端的会话已经建立」。
    pub(super) fn mark_session(&self, peer: IdentityId) {
        if let Ok(mut peers) = self.sessions.lock()
            && !peers.contains(&peer)
        {
            peers.push(peer);
        }
    }

    /// 记下「这个对端的会话没了」，下一次发送前会重新握手。
    pub(super) fn clear_session(&self, peer: IdentityId) {
        if let Ok(mut peers) = self.sessions.lock() {
            peers.retain(|known| *known != peer);
        }
    }

    fn recorded_node(&self) -> Option<Arc<Node>> {
        self.start.lock().ok().and_then(|state| state.node.clone())
    }

    fn recorded_failure(&self) -> Option<ClientApiError> {
        self.start
            .lock()
            .ok()
            .and_then(|state| state.failure.clone())
    }
}
