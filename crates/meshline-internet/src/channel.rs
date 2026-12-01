// SPDX-License-Identifier: GPL-3.0-or-later
//! 互联网通道实现（规格「2. 网络层」）。
//!
//! 一条通道 = 一个 libp2p swarm（QUIC + TCP，Noise，identify，ping，DCUtR，circuit relay v2，
//! 定长帧流协议）+ 一个驱动循环 + 本文件的收发面。
//!
//! 发送顺序由 [`DialPlan`] 固定：先直连（QUIC 与 TCP 并行拨号），直连确实失败之后才考虑中继；
//! 回退的三个触发条件与探测节奏见 [`crate::policy`]。上层看到的是 `Channel` trait：它拿不到任何
//! libp2p 类型，也不需要知道这次走的是直连还是中继。
//!
//! [`InternetChannel::new`] 保留给尚未接线的装配（`meshline-node` 目前只列出通道种类）：它建出
//! 一个未启动的通道，收发明确报错。真正可用的通道由 [`InternetChannel::start`] 建出。

mod dial;
mod impl_channel;
mod observe;

use std::sync::Arc;
use std::time::Duration;

use libp2p::identity::Keypair;
use libp2p_stream::Control;
use meshline_transport::{Capability, ChannelError, ChannelKind, Inbound};
use tokio::sync::{Mutex, mpsc};

use crate::behaviour::build;
use crate::config::{InternetConfig, RelayMode};
use crate::dht::{self, DhtHandle, DhtSwitch};
use crate::driver::{Driver, protocol as frame_protocol};
use crate::error::InternetError;
use crate::identity::node_id_of_keypair;
use crate::plan::{DialPlan, RelayAvailability};
use crate::policy::DialPolicy;
use crate::state::Shared;

/// 互联网通道：打洞直连优先，中继可选。
pub struct InternetChannel {
    inner: Option<Started>,
    plan: DialPlan,
    max_frame: usize,
    policy: DialPolicy,
}

struct Started {
    shared: Arc<Shared>,
    control: Mutex<Control>,
    inbound: Mutex<mpsc::UnboundedReceiver<Inbound>>,
    dht: DhtHandle,
}

impl InternetChannel {
    /// 建一个**未启动**的通道。
    ///
    /// `relay` 只影响对外报告的计划形状；`max_payload` 是单帧上限。收发会返回
    /// [`ChannelError::Unavailable`]，因为真正联网必须显式 [`InternetChannel::start`]——装配
    /// 阶段凭空联网不应发生。
    #[must_use]
    pub fn new(relay: RelayAvailability, max_payload: usize) -> Self {
        Self {
            inner: None,
            plan: DialPlan::for_peer(relay),
            max_frame: max_payload,
            policy: DialPolicy::default(),
        }
    }

    /// 按配置启动一条可用通道，并生成一个新的 ed25519 身份。
    ///
    /// 需要在 Tokio 运行时内调用（驱动循环是一个后台任务）。
    ///
    /// # Errors
    ///
    /// 传输栈、行为组合或帧协议注册失败时返回错误。
    pub async fn start(config: InternetConfig) -> Result<Self, InternetError> {
        Self::start_with_identity(Keypair::generate_ed25519(), config).await
    }

    /// 用固定的 32 字节种子启动一条通道：同一个种子永远得到同一个 libp2p 身份。
    ///
    /// 装配层用它让「节点标识」跨重启稳定——发现记录（`peer`/`relay`/`storage`）的键由这把钥匙
    /// 算出来，身份每次启动都换就等于每次换一个 DHT 键空间里的位置。
    ///
    /// # Errors
    ///
    /// 同 [`InternetChannel::start`]。
    pub async fn start_from_seed(
        seed: &[u8; 32],
        config: InternetConfig,
    ) -> Result<Self, InternetError> {
        let key = libp2p::identity::Keypair::ed25519_from_bytes(seed.to_vec())
            .map_err(InternetError::transport)?;
        Self::start_with_identity(key, config).await
    }

    /// 按配置启动一条可用通道，使用给定的身份。
    ///
    /// # Errors
    ///
    /// 同 [`InternetChannel::start`]，另外身份不是 ed25519 时也会失败。
    pub async fn start_with_identity(
        key: Keypair,
        config: InternetConfig,
    ) -> Result<Self, InternetError> {
        let local_node = node_id_of_keypair(&key)?;
        let built = build(key, &config)?;
        let (commands, command_rx) = mpsc::unbounded_channel();
        let local_peer = *built.swarm.local_peer_id();
        let shared = Shared::new(local_node, local_peer, config.max_frame, commands);
        let mut control = built.control;
        let incoming = control
            .accept(frame_protocol())
            .map_err(InternetError::behaviour)?;
        let lookups = control
            .accept(dht::lookup_protocol())
            .map_err(InternetError::behaviour)?;
        let (inbound_tx, inbound_rx) = mpsc::unbounded_channel();
        let (dht_commands, dht_commands_rx) = mpsc::unbounded_channel();
        let dht = DhtHandle::new(dht_commands.clone(), Arc::clone(&shared), control.clone());
        let probe_interval = config
            .policy
            .direct_probe_interval
            .max(Duration::from_millis(50));
        tokio::spawn(
            Driver {
                swarm: built.swarm,
                incoming,
                shared: Arc::clone(&shared),
                commands: command_rx,
                inbound: inbound_tx,
                probe_interval,
                dht: DhtSwitch::new(),
                dht_commands: dht_commands_rx,
                dht_sender: dht_commands,
                lookups,
            }
            .run(),
        );
        let relay = match config.relay {
            RelayMode::Disabled => RelayAvailability::Unavailable,
            RelayMode::Client { .. } | RelayMode::Server { .. } => RelayAvailability::Available,
        };
        Ok(Self {
            inner: Some(Started {
                shared,
                control: Mutex::new(control),
                inbound: Mutex::new(inbound_rx),
                dht,
            }),
            plan: DialPlan::for_peer(relay),
            max_frame: config.max_frame,
            policy: config.policy,
        })
    }

    fn started(&self) -> Result<&Started, ChannelError> {
        self.inner.as_ref().ok_or(ChannelError::Unavailable {
            kind: ChannelKind::Internet,
            pending: "channel not started: call InternetChannel::start before sending",
        })
    }

    fn capability(&self) -> Capability {
        Capability {
            kind: ChannelKind::Internet,
            mtu: self.max_frame,
            // QUIC 与 TCP 流都保证顺序与送达；丢包由它们自己重传。
            reliability: meshline_transport::Reliability::Reliable,
            // 公网流量按资源成本计为常规；硬币计价不在这里（`C-INC-7`）。
            cost: meshline_transport::CostClass::Nominal,
            availability: meshline_transport::Availability::Continuous,
            // 互联网链路的带宽与时延不可预知，留 0 表示未知，而不是假装一个数字。
            bandwidth_bps: 0,
            rtt_millis: 0,
        }
    }
}
