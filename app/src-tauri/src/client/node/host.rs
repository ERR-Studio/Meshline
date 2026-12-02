// SPDX-License-Identifier: GPL-3.0-or-later
//! 承载一个真的 `meshline_node::Node` 的宿主：自己的运行时、一次懒启动、一份本端记录、一条事件流。
//!
//! 三件事只在这里发生：
//! - **启动**：第一次有人要数据时才起节点。起不来就把失败记下来，之后每一次调用都返回同一条原因，
//!   而不是先返回空列表让人以为「没有会话」。
//! - **运行时**：外壳的命令跑在 Tauri 的阻塞线程池里，这里因此自带一个多线程运行时并 `block_on`；
//!   节点要求自己在运行时上下文里启动（服务循环是 `tokio::spawn` 出去的）。
//! - **事件**：节点推来的消息由 [`super::pump`] 接住并转给外壳的 sink。
//!
//! 消息本身不在这里留副本：历史在节点的盘上（`node.data_dir/history/`），重启之后仍然在。

mod vault;

use std::sync::{Arc, Mutex};

use meshline_node::Node;
use meshline_node::contacts::{Contact, ContactBook};
use meshline_node::node::now_ms;
use meshline_node::vault::Vault;
use tokio::runtime::Runtime;
use tokio::sync::Mutex as AsyncMutex;

use super::config::NodeProfile;
use super::pump::{self, UiEvent};
use super::session::Sessions;
use crate::client::errors::ClientApiError;

/// 外壳拿一条事件去干什么（推给窗口）。测试里可以是「什么都不做」。
pub(super) type Sink = Arc<dyn Fn(UiEvent) + Send + Sync>;

/// 节点的启动结果：要么是一个节点，要么是那条起不来的原因。
///
/// 另外记着解锁本端状态库的钥匙与界面交进来的口令：设备密钥来自 OS 密钥库时口令是 `None`，节点
/// 自己就能解锁；没有密钥库时界面必须给一次口令，否则启动失败的理由是「锁着」，而不是「数据坏了」。
#[derive(Default)]
struct StartState {
    node: Option<Arc<Node>>,
    vault: Option<Vault>,
    passphrase: Option<String>,
    failure: Option<ClientApiError>,
}

/// 节点宿主。
pub(super) struct NodeHost {
    profile: Result<NodeProfile, ClientApiError>,
    runtime: Result<Runtime, String>,
    start: Mutex<StartState>,
    /// 让并发的第一次调用只起一个节点。
    start_lock: AsyncMutex<()>,
    /// 事件推给谁。没有 sink 时事件只落进记录。
    sink: Mutex<Option<Sink>>,
    /// 每个对端的会话状态。
    sessions: Sessions,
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
            sink: Mutex::new(None),
            sessions: Sessions::default(),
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
        // 首次启动：目录里还没有 `vault.toml`。节点自己的解锁路径会先撞上「缺身份」，把一条
        // 「节点起不来」交给界面，而界面只在「锁着」时才进解锁屏——于是没有人有机会设那句口令。
        // 这里先报「锁着」：界面因此进解锁屏（`vaultSetup` 让它输两遍），口令建库、造身份、起节点。
        if self.vault_setup_required() {
            let failure = ClientApiError::vault_locked(
                "startup",
                "本机还没有状态库：设一句口令，它会封盘本端状态并生成本端身份".to_owned(),
            );
            self.remember(&failure);
            return Err(failure);
        }
        // 先解锁本端状态库：锁着就没有节点，而「锁着」是一条要界面的口令、不是一条坏消息。
        // 解锁失败与启动失败一样记下来：之后每一次调用都返回同一条原因，而不是先返回空列表。
        let vault = match self.vault() {
            Ok(vault) => vault,
            Err(failure) => {
                self.remember(&failure);
                return Err(failure);
            }
        };
        // 首次启动：配置与状态库都在了，这一台还没有身份。造一把，再起节点。
        if let Err(failure) = self.ensure_identity() {
            self.remember(&failure);
            return Err(failure);
        }
        match Node::start_with_vault(&path, vault, None).await {
            Ok(node) => {
                if let Ok(mut state) = self.start.lock() {
                    state.node = Some(Arc::clone(&node));
                }
                pump::spawn(&node, self);
                Ok(node)
            }
            Err(error) => {
                let failure = super::error::start_failure(&error);
                self.remember(&failure);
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
    ///
    /// 联系人簿是密文，所以要先有解锁好的状态库：节点起来之后用启动时那一把，没起来就先解锁。
    pub(super) fn contacts(&self, operation: &str) -> Result<Vec<Contact>, ClientApiError> {
        let path = self.profile()?.contacts_path();
        let vault = self.vault().map_err(|failure| ClientApiError {
            operation: operation.to_owned(),
            ..failure
        })?;
        ContactBook::load(&vault, path, now_ms())
            .map(|book| book.contacts().to_vec())
            .map_err(|error| ClientApiError::internal(operation, error.to_string()))
    }

    /// 每个对端的会话状态。
    pub(super) fn sessions(&self) -> &Sessions {
        &self.sessions
    }

    /// 记下这一次失败，之后每次调用都回答同一条原因。
    fn remember(&self, failure: &ClientApiError) {
        if let Ok(mut state) = self.start.lock() {
            state.failure = Some(failure.clone());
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
