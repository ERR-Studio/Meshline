// SPDX-License-Identifier: GPL-3.0-or-later
//! 入站记录的准入：验签、键归属、时间，以及 ADR-0012 的写入配额。
//!
//! 这是 `meshline-internet` 的 [`Admission`] 实现。DHT 服务端会收到任何对端投来的记录，读取侧
//! 的验证拦得住坏记录被**信任**，但拦不住坏记录占**容量**：一个对端可以投几千条垃圾把本地记录池
//! 塞满，让正当的写入被拒。所以准入必须在落盘之前发生。
//!
//! 配额与 [`crate::Discovery::publish`] 共用同一本账：自己发得多，别人替自己代传的空间就少。

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use meshline_internet::Admission;

use crate::quota::Quota;
use crate::record::Record;

/// 一条入站记录要过的那道门。
pub(crate) struct RecordAdmission {
    quota: Arc<Mutex<Quota>>,
}

impl RecordAdmission {
    pub(crate) fn new(quota: Arc<Mutex<Quota>>) -> Self {
        Self { quota }
    }
}

impl Admission for RecordAdmission {
    fn admit(&self, key: &[u8; 32], value: &[u8]) -> bool {
        let Ok(record) = Record::decode(value) else {
            return false;
        };
        if record.key().as_bytes() != key {
            return false;
        }
        let now = unix_now();
        if record.verify(now).is_err() {
            return false;
        }
        self.quota
            .lock()
            .map(|mut quota| quota.admit(record.signer(), record.kind(), now))
            .unwrap_or(false)
    }
}

/// 当前 Unix 秒。准入发生在驱动循环里，调用方不带时钟，因此这里读系统时钟。
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::RecordKey;
    use crate::record::PeerInfo;
    use crate::{Key, Payload};

    fn peer_record(key: &Key) -> Record {
        Record::seal(
            Payload::Peer(PeerInfo {
                addresses: vec!["/ip4/198.51.100.7/tcp/4001".to_owned()],
                observed: Vec::new(),
                next_punch_at: 0,
            }),
            unix_now(),
            key,
        )
        .expect("seals")
    }

    #[test]
    fn a_valid_record_is_admitted_under_its_own_key() {
        let key = Key::generate().expect("randomness");
        let record = peer_record(&key);
        let admission = RecordAdmission::new(Arc::new(Mutex::new(Quota::new())));
        assert!(admission.admit(record.key().as_bytes(), &record.encode().expect("encodes")));
    }

    #[test]
    fn garbage_and_misfiled_records_are_refused_before_they_take_up_space() {
        let key = Key::generate().expect("randomness");
        let record = peer_record(&key);
        let encoded = record.encode().expect("encodes");
        let admission = RecordAdmission::new(Arc::new(Mutex::new(Quota::new())));
        assert!(!admission.admit(&[0u8; 32], b"not a record at all"));
        assert!(
            !admission.admit(RecordKey::storage(&key.public()).as_bytes(), &encoded),
            "a peer record filed under a storage key is not admitted"
        );
    }

    #[test]
    fn one_signer_cannot_fill_the_store_past_the_daily_quota() {
        let key = Key::generate().expect("randomness");
        let record = peer_record(&key);
        let encoded = record.encode().expect("encodes");
        let admission = RecordAdmission::new(Arc::new(Mutex::new(Quota::new())));
        for _ in 0..crate::quota::WRITES_PER_DAY {
            assert!(admission.admit(record.key().as_bytes(), &encoded));
        }
        assert!(
            !admission.admit(record.key().as_bytes(), &encoded),
            "the 201st record from the same signer is refused"
        );
    }
}
