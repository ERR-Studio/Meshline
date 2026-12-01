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
use libp2p::{Multiaddr, PeerId, StreamProtocol, Swarm, dcutr, identify, relay};
use libp2p_stream::IncomingStreams;
use meshline_transport::{Inbound, frame};
use tokio::sync::mpsc;

use crate::behaviour::{Behaviour, BehaviourEvent, FRAME_PROTOCOL};
use crate::dht::{DhtCommand, DhtSwitch};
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
    /// DHT 查询的等待者表。
    pub(crate) dht: DhtSwitch,
    /// 本端下发的 DHT 命令。
    pub(crate) dht_commands: mpsc::UnboundedReceiver<DhtCommand>,
    /// 交给入站代理查询处理任务的发送端。
    pub(crate) dht_sender: mpsc::UnboundedSender<DhtCommand>,
    /// 一跳代理查询的入站流。
    pub(crate) lookups: IncomingStreams,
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
                Some(command) = self.dht_commands.recv() => self.dht_command(command),
                Some((peer, stream)) = self.incoming.next() => {
                    self.on_inbound_stream(peer, stream);
                }
                Some((_peer, stream)) = self.lookups.next() => self.on_lookup(stream),
                _ = probe.tick() => self.probe_direct(),
            }
        }
    }

    fn on_command(&mut self, command: Command) {
        match command {
            Command::Dial(addr) => {
                // 用 `PortUse::New` 拨号：让内核挑一个空闲的本地端口，而不是复用监听端口。
                // 复用监听端口时，上一次拨号的 socket 还躺在 TIME_WAIT 里，下一次拨号会直接拿到
                // EADDRINUSE——那会让「一条 bootstrap 条目挂掉」连累后面所有拨号。
                if let Err(_error) = self.swarm.dial(dial_opts(addr)) {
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
                let known = self.shared.addresses_of(peer_id);
                self.note_peer_addresses(peer_id, known);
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
            })) => self.note_peer_addresses(peer_id, info.listen_addrs),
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
            SwarmEvent::Behaviour(BehaviourEvent::Kad(event)) => self.dht_event(event),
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

/// 把一个多地址变成一次显式拨号：本地端口由内核挑，地址里带 `/p2p/` 时钉住对端身份。
fn dial_opts(address: Multiaddr) -> libp2p::swarm::dial_opts::DialOpts {
    use libp2p::multiaddr::Protocol;
    use libp2p::swarm::dial_opts::DialOpts;

    // 取最后一个 `/p2p/`：电路地址里它前面还有一个中继的 `/p2p/`，目的地才是最后那个。
    let mut peer = None;
    for protocol in address.iter() {
        if let Protocol::P2p(found) = protocol {
            peer = Some(found);
        }
    }
    match peer {
        Some(peer) => DialOpts::peer_id(peer)
            .addresses(vec![address])
            .allocate_new_port()
            .build(),
        None => DialOpts::unknown_peer_id()
            .address(address)
            .allocate_new_port()
            .build(),
    }
}

/// 帧协议名，供测试直接引用。
pub(crate) fn protocol() -> StreamProtocol {
    StreamProtocol::new(FRAME_PROTOCOL)
}
