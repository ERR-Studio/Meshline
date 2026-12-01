// SPDX-License-Identifier: GPL-3.0-or-later
//! 封盘布局的属性测试（`B3`：密码与线格式路径用属性测试）。
//!
//! 三条性质：任意长度、任意内容的载荷都能原样读回；用途不同的密文互不相通；任何截断都失败关闭。

use proptest::prelude::*;

use crate::vault::{StateKey, format};

fn key() -> StateKey {
    StateKey::generate().expect("a random key")
}

proptest! {
    #[test]
    fn any_payload_round_trips_through_both_layouts(payload in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let key = key();
        let file = key.seal_file("4f2a.group", &payload).expect("seal a file");
        prop_assert!(format::is_sealed(&file));
        prop_assert_eq!(key.open_file("4f2a.group", &file).expect("open the file"), payload.clone());

        let record = key.seal_record("direct-11.log", &payload).expect("seal a record");
        prop_assert_eq!(key.open_record("direct-11.log", &record).expect("open the record"), payload);
    }

    #[test]
    fn a_payload_only_opens_under_its_own_purpose(payload in proptest::collection::vec(any::<u8>(), 1..512)) {
        let key = key();
        let sealed = key.seal_file("4f2a.group", &payload).expect("seal");
        prop_assert!(key.open_file("9b1c.channel", &sealed).is_err(), "a file moved to another slot must not open");

        let record = key.seal_record("direct-11.log", &payload).expect("seal");
        prop_assert!(key.open_record("group-11.log", &record).is_err(), "a record moved to another log must not open");
    }

    #[test]
    fn any_truncation_fails_closed(payload in proptest::collection::vec(any::<u8>(), 1..512), cut in 1_usize..64) {
        let key = key();
        let file = key.seal_file("contacts.toml", &payload).expect("seal");
        let keep = file.len().saturating_sub(cut);
        let short = &file[..keep];
        prop_assert!(key.open_file("contacts.toml", short).is_err(), "a truncated file must not open");

        let record = key.seal_record("identity.key", &payload).expect("seal");
        let keep = record.len().saturating_sub(cut);
        let short = &record[..keep];
        prop_assert!(key.open_record("identity.key", short).is_err(), "a truncated record must not open");
    }
}
