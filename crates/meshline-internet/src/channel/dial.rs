// SPDX-License-Identifier: GPL-3.0-or-later
//! 连接建立：严格按 [`DialPlan`] 走，直连先试，失败才落到中继。

use libp2p::PeerId;
use meshline_core::NodeId;
use meshline_transport::{ChannelError, ChannelKind};

use super::{InternetChannel, Started};
use crate::plan::{DialPlan, RelayAvailability};
use crate::wait;

impl InternetChannel {
    /// 按 [`DialPlan`] 建立连接：直连先试，确实失败才落到中继。
    pub(super) async fn connect(
        &self,
        started: &Started,
        peer_id: PeerId,
        node: NodeId,
    ) -> Result<(), ChannelError> {
        let shared = &started.shared;
        let relay = if shared.has_relay_path(peer_id) {
            RelayAvailability::Available
        } else {
            RelayAvailability::Unavailable
        };
        let plan = DialPlan::for_peer(relay);
        if plan
            .attempts()
            .iter()
            .all(|path| shared.candidates(peer_id, *path).is_empty())
        {
            return Err(ChannelError::NoAddress {
                peer: node,
                kind: ChannelKind::Internet,
            });
        }
        let budget = shared
            .policies_with(peer_id, self.policy)
            .policy()
            .direct_timeout;
        for path in plan.attempts() {
            let candidates = shared.candidates(peer_id, *path);
            if candidates.is_empty() {
                continue;
            }
            for addr in candidates {
                shared.dial(addr);
            }
            if wait::connected(shared, peer_id, budget).await {
                shared.set_path(peer_id, *path);
                return Ok(());
            }
        }
        Err(ChannelError::PeerUnreachable { peer: node })
    }
}
