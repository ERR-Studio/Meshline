// SPDX-License-Identifier: GPL-3.0-or-later
//! `Channel` trait 的互联网实现：`send` 建连并按 DialPlan 走，`recv` 取驱动循环收下的密文帧。

use async_trait::async_trait;
use libp2p::{Multiaddr, StreamProtocol};
use meshline_core::NodeId;
use meshline_transport::{
    Capability, Channel, ChannelError, ChannelKind, Inbound, PeerAddr, Receipt,
};

use super::InternetChannel;
use crate::behaviour::FRAME_PROTOCOL;
use crate::identity::peer_id_of;

#[async_trait]
impl Channel for InternetChannel {
    fn kind(&self) -> ChannelKind {
        ChannelKind::Internet
    }

    fn capability(&self) -> Capability {
        self.capability()
    }

    async fn send(&self, peer: &NodeId, payload: &[u8]) -> Result<Receipt, ChannelError> {
        let started = self.started()?;
        if payload.len() > self.max_frame {
            return Err(ChannelError::TooLarge {
                limit: self.max_frame,
                size: payload.len(),
                kind: ChannelKind::Internet,
            });
        }
        let peer_id = peer_id_of(*peer).map_err(|_| ChannelError::NoAddress {
            peer: *peer,
            kind: ChannelKind::Internet,
        })?;
        if !started.shared.is_connected(peer_id) {
            self.connect(started, peer_id, *peer).await?;
        }
        let frame =
            meshline_transport::frame::encode(payload, self.max_frame).map_err(|error| {
                ChannelError::Malformed {
                    kind: ChannelKind::Internet,
                    reason: match error {
                        meshline_transport::frame::FrameError::TooLarge { .. } => {
                            "payload too large"
                        }
                        meshline_transport::frame::FrameError::LengthOutOfRange { .. } => {
                            "length out of range"
                        }
                    },
                }
            })?;
        let mut control = started.control.lock().await;
        let mut stream: libp2p::swarm::Stream = control
            .open_stream(peer_id, StreamProtocol::new(FRAME_PROTOCOL))
            .await
            .map_err(|_| ChannelError::PeerUnreachable { peer: *peer })?;
        drop(control);
        use futures::io::AsyncWriteExt;
        stream
            .write_all(&frame)
            .await
            .map_err(|_| ChannelError::PeerUnreachable { peer: *peer })?;
        stream
            .close()
            .await
            .map_err(|_| ChannelError::PeerUnreachable { peer: *peer })?;
        Ok(Receipt {
            bytes: payload.len(),
        })
    }

    async fn recv(&self) -> Result<Inbound, ChannelError> {
        let started = self.started()?;
        let mut inbound = started.inbound.lock().await;
        inbound.recv().await.ok_or(ChannelError::Closed {
            kind: ChannelKind::Internet,
        })
    }

    async fn register(&self, addr: &PeerAddr) -> Result<(), ChannelError> {
        let started = self.started()?;
        let Some(endpoint) = addr.endpoint.as_ref() else {
            return Err(ChannelError::NoAddress {
                peer: addr.node,
                kind: ChannelKind::Internet,
            });
        };
        let multiaddr = Multiaddr::try_from(endpoint.as_bytes().to_vec()).map_err(|_| {
            ChannelError::Malformed {
                kind: ChannelKind::Internet,
                reason: "endpoint is not an encoded multiaddr",
            }
        })?;
        started
            .shared
            .register(addr.node, multiaddr)
            .map_err(|_| ChannelError::NoAddress {
                peer: addr.node,
                kind: ChannelKind::Internet,
            })
    }
}
