//! swarm 驱动循环：把 libp2p 的事件翻译成通道状态，并执行拨号与直连探测。
//!
//! 循环里只做翻译：状态写入 [`Shared`]，入站帧交给通道的队列。策略（先直连、后中继、每
//! [`crate::policy::DialPolicy::direct_probe_interval`] 探测一次直连）由 [`Shared`] 里的
//! [`crate::policy::PathPolicy`] 持有，这里只负责把观测喂给它。

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::io::AsyncReadExt;
use libp2p::swarm::SwarmEvent;
use libp2p::{PeerId, StreamProtocol, Swarm, dcutr, identify, relay};
use libp2p_stream::IncomingStreams;
use meshline_transport::{Inbound, frame};
use tokio::sync::mpsc;

use crate::behaviour::{Behaviour, BehaviourEvent, FRAME_PROTOCOL};
use crate::identity::node_id_of;
use crate::plan::Path;
use crate::state::{Command, Shared, is_relayed};

/// 驱动循环的运行参数。
pub(crate) struct Driver {
    pub(crate) swarm: Swarm<Behaviour>,
    pub(crate) incoming: IncomingStreams,
    pub(crate) shared: Arc<Shared>,
    pub(crate) commands: mpsc::UnboundedReceiver<Command>,
    pub(crate) inbound: mpsc::UnboundedSender<Inbound>,
    pub(crate) probe_interval: Duration,
}

impl Driver {
    /// 一直跑到 swarm 结束（或所有句柄被丢弃）。
    pub(crate) async fn run(mut self) {
        let mut probe = tokio::time::interval(self.probe_interval);
        probe.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                event = self.swarm.select_next_some() => self.on_swarm_event(event),
                Some(command) = self.commands.recv() => self.on_command(command),
                Some((peer, stream)) = self.incoming.next() => {
                    self.on_inbound_stream(peer, stream);
                }
                _ = probe.tick() => self.probe_direct(),
            }
        }
    }

    fn on_command(&mut self, command: Command) {
        match command {
            Command::Dial(addr) => {
                if let Err(_error) = self.swarm.dial(addr) {
                    // 拨号失败不需要单独上报：策略会继续看后续事件，超时由等待预算兜底。
                }
            }
        }
    }

    fn on_swarm_event(&mut self, event: SwarmEvent<BehaviourEvent>) {
        match event {
            SwarmEvent::NewListenAddr { address, .. } => self.shared.record_listen(address),
            SwarmEvent::ExternalAddrConfirmed { address } => self.shared.record_external(address),
            SwarmEvent::ConnectionEstablished {
                peer_id, endpoint, ..
            } => {
                let remote = endpoint.get_remote_address();
                self.shared.mark_connected(peer_id);
                self.shared.learn_addrs(peer_id, vec![remote.clone()]);
                if is_relayed(remote) {
                    self.shared.set_path(peer_id, Path::Relay);
                } else {
                    self.shared.set_path(peer_id, Path::Direct);
                    self.shared.note_direct(peer_id);
                }
            }
            SwarmEvent::ConnectionClosed { peer_id, .. } => {
                if !self.swarm.is_connected(&peer_id) {
                    self.shared.mark_disconnected(peer_id);
                }
            }
            SwarmEvent::Behaviour(BehaviourEvent::Identify(identify::Event::Received {
                peer_id,
                info,
                ..
            })) => self.shared.learn_addrs(peer_id, info.listen_addrs),
            SwarmEvent::Behaviour(BehaviourEvent::Dcutr(dcutr::Event {
                remote_peer_id,
                result,
            })) => match result {
                Ok(_) => {
                    self.shared.set_path(remote_peer_id, Path::Direct);
                    self.shared.note_direct(remote_peer_id);
                }
                Err(_) => {
                    if let Some(trigger) = self.shared.note_hole_punch_failure(remote_peer_id) {
                        self.shared.record_trigger(remote_peer_id, trigger);
                    }
                }
            },
            SwarmEvent::Behaviour(BehaviourEvent::RelayClient(
                relay::client::Event::ReservationReqAccepted { .. },
            )) => {}
            _ => {}
        }
    }

    fn on_inbound_stream(&self, peer: PeerId, stream: libp2p::swarm::Stream) {
        let Some(from) = node_id_of(peer).ok() else {
            return;
        };
        let sink = self.inbound.clone();
        let limit = self.shared.max_frame();
        tokio::spawn(async move {
            let mut stream = stream;
            let mut header = [0u8; frame::HEADER_LEN];
            if stream.read_exact(&mut header).await.is_err() {
                return;
            }
            let declared = u32::from_be_bytes(header) as usize;
            if declared > limit {
                return;
            }
            let mut payload = vec![0u8; declared];
            if stream.read_exact(&mut payload).await.is_err() {
                return;
            }
            let _ = sink.send(Inbound { from, payload });
        });
    }

    /// 中继会话上每 `probe_interval` 试一次直连；成功由 ConnectionEstablished 事件接管切换。
    fn probe_direct(&mut self) {
        let peers: Vec<PeerId> = self.swarm.connected_peers().copied().collect();
        for peer in peers {
            if self.shared.path_of(peer) != Some(Path::Relay) || !self.shared.take_probe_due(peer) {
                continue;
            }
            for addr in self.shared.candidates(peer, Path::Direct) {
                self.shared.dial(addr);
            }
        }
    }
}

/// 帧协议名，供测试直接引用。
pub(crate) fn protocol() -> StreamProtocol {
    StreamProtocol::new(FRAME_PROTOCOL)
}
