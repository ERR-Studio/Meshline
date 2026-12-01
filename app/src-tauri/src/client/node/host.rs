//! 承载一个真的 `meshline_node::Node` 的宿主：自己的运行时、一次懒启动、一份本端记录、一条事件流。
//!
//! 四件事只在这里发生：
//! - **启动**：第一次有人要数据时才起节点。起不来就把失败记下来，之后每一次调用都返回同一条原因，
//!   而不是先返回空列表让人以为「没有会话」。
//! - **运行时**：外壳的命令跑在 Tauri 的阻塞线程池里，这里因此自带一个多线程运行时并 `block_on`；
//!   节点要求自己在运行时上下文里启动（服务循环是 `tokio::spawn` 出去的）。
//! - **记录**：发出去与收进来的消息都落在 [`Transcript`] 里。
//! - **事件**：节点推来的消息由 [`super::pump`] 接住，记进记录并转给外壳的 sink。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    /// 事件推给谁。没有 sink 时事件只落进记录。
    sink: Mutex<Option<Sink>>,
    /// 已经与哪些对端握过手（会话在本端成立）。
    handshaked: Mutex<BTreeSet<IdentityId>>,
    /// 每个对端最近一次发送的时间。
    sent_at: Mutex<BTreeMap<IdentityId, Instant>>,
    /// 每个对端最近一次「已投递」确认的时间。
    confirmed_at: Mutex<BTreeMap<IdentityId, Instant>>,
    /// 每个对端一把发送锁：同一对端的握手与发送不并发。
    send_locks: Mutex<BTreeMap<IdentityId, Arc<AsyncMutex<()>>>>,
    /// 先于本端记录到达的确认。确认可能比 `send_direct` 的返回值早，那时本端还不知道它属于哪个会话。
    early_confirmations: Mutex<BTreeSet<meshline_core::MessageId>>,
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
            sink: Mutex::new(None),
            handshaked: Mutex::new(BTreeSet::new()),
            sent_at: Mutex::new(BTreeMap::new()),
            confirmed_at: Mutex::new(BTreeMap::new()),
            send_locks: Mutex::new(BTreeMap::new()),
            early_confirmations: Mutex::new(BTreeSet::new()),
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
                pump::spawn(&node, self);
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

    /// 同一对端的发送排队走：一次握手 + 一次发送，不会两条同时在路上。
    pub(super) fn send_lock(&self, peer: IdentityId) -> Arc<AsyncMutex<()>> {
        let mut locks = match self.send_locks.lock() {
            Ok(locks) => locks,
            Err(poisoned) => poisoned.into_inner(),
        };
        Arc::clone(locks.entry(peer).or_default())
    }

    /// 记下「这个对端的会话在本端成立」。
    pub(super) fn mark_handshaked(&self, peer: IdentityId) {
        if let Ok(mut peers) = self.handshaked.lock() {
            peers.insert(peer);
        }
    }

    /// 记下一条消息刚发出去。
    pub(super) fn note_sent(&self, peer: IdentityId) {
        if let Ok(mut sent) = self.sent_at.lock() {
            sent.insert(peer, Instant::now());
        }
    }

    /// 一条确认到了，但本端还不知道它属于哪个会话（消息记录还没写进去）。
    pub(super) fn remember_confirmation(&self, id: meshline_core::MessageId) {
        if let Ok(mut ids) = self.early_confirmations.lock() {
            ids.insert(id);
        }
    }

    /// 这条消息的确认是不是先到过。取走之后不再重复计数。
    pub(super) fn take_confirmation(&self, id: &meshline_core::MessageId) -> bool {
        self.early_confirmations
            .lock()
            .map(|mut ids| ids.remove(id))
            .unwrap_or(false)
    }

    /// 记下这个对端确认收到了一条消息（「已投递」推进）。
    pub(super) fn note_confirmed(&self, peer: IdentityId) {
        if let Ok(mut confirmed) = self.confirmed_at.lock() {
            confirmed.insert(peer, Instant::now());
        }
    }

    /// 是否还需要握手：本端还没与它对过手，或者上一次发送一直没有被确认。
    ///
    /// 后一种情况是对端重启的痕迹：它的会话在内存里没了，而本端那条消息停在「已上链待投递」。
    pub(super) fn needs_handshake(&self, peer: IdentityId) -> bool {
        let handshaked = self
            .handshaked
            .lock()
            .map(|peers| peers.contains(&peer))
            .unwrap_or(false);
        if !handshaked {
            return true;
        }
        self.outstanding_send(peer)
    }

    fn outstanding_send(&self, peer: IdentityId) -> bool {
        let sent = self
            .sent_at
            .lock()
            .ok()
            .and_then(|sent| sent.get(&peer).copied());
        let confirmed = self
            .confirmed_at
            .lock()
            .ok()
            .and_then(|confirmed| confirmed.get(&peer).copied());
        match (sent, confirmed) {
            (Some(sent), Some(confirmed)) => confirmed < sent,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// 在确认到来之前等一下：同一会话下连续发送不该因为「还没确认」就重新握手。
    ///
    /// 等不到就说明那条消息大概到不了对端（对端重启过），这时重新握手是唯一能恢复的路。
    pub(super) async fn wait_confirmed(&self, peer: IdentityId, budget: Duration) {
        let deadline = Instant::now() + budget;
        while self.outstanding_send(peer) {
            if Instant::now() >= deadline {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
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
