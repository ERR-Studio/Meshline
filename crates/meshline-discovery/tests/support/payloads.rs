// SPDX-License-Identifier: GPL-3.0-or-later
//! 九种记录类型各一条样例负载，用于逐个往返。

use meshline_discovery::Payload;
use meshline_discovery::key::DayBucket;
use meshline_discovery::record;

/// 每种记录类型各一条样例负载，用于逐个往返。
pub fn sample_payloads(channel: [u8; 32], day: DayBucket) -> Vec<Payload> {
    vec![
        Payload::Peer(meshline_discovery::record::PeerInfo {
            addresses: vec!["/ip4/198.51.100.7/tcp/4001".to_owned()],
            observed: vec!["/ip4/203.0.113.9/tcp/1234".to_owned()],
            next_punch_at: 1_700_000_100,
        }),
        Payload::Relay(record::RelayInfo {
            addresses: vec!["/ip4/198.51.100.8/tcp/4001".to_owned()],
            tier: 2,
            price_hint: 1,
            hop_protocol: "/meshline/hop/1.0.0".to_owned(),
        }),
        Payload::Storage(record::StorageInfo {
            addresses: vec!["/ip4/198.51.100.9/tcp/4001".to_owned()],
            free_tier: 3,
            stake: [0x11; 32],
        }),
        Payload::Mailbox {
            key: *meshline_discovery::RecordKey::mailbox()
                .expect("randomness")
                .as_bytes(),
            public_key: [0x22; 32],
            next_hop: Some("/ip4/198.51.100.10/tcp/4001".to_owned()),
        },
        Payload::Inbox(record::ChannelInfo {
            channel_id: channel,
            day: day.index(),
            body: vec![0x33; 12],
        }),
        Payload::Channel(record::ChannelInfo {
            channel_id: channel,
            day: day.index(),
            body: vec![0x44; 24],
        }),
        Payload::Manifest {
            content_root: [0x55; 32],
            manifest: vec![0x66; 16],
        },
        Payload::Bootstrap(vec![0x77; 8]),
        Payload::Revocation {
            identity: [0x88; 32],
            chain_ref: [0x99; 32],
        },
    ]
}
