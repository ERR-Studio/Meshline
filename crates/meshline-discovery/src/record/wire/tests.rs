// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn every_field_round_trips() {
    let mut writer = Writer::new();
    writer
        .u8(7)
        .u32(70_000)
        .u64(u64::MAX)
        .bytes(b"short")
        .expect("fits")
        .blob(b"longer payload")
        .expect("fits");
    let encoded = writer.finish();

    let mut reader = Reader::new(&encoded);
    assert_eq!(reader.u8().expect("byte"), 7);
    assert_eq!(reader.u32().expect("word"), 70_000);
    assert_eq!(reader.u64().expect("double word"), u64::MAX);
    assert_eq!(reader.bytes().expect("bytes"), b"short");
    assert_eq!(reader.blob().expect("blob"), b"longer payload");
    reader.finish().expect("nothing left");
}

#[test]
fn a_truncated_input_is_an_error_not_a_panic() {
    let mut writer = Writer::new();
    writer.bytes(b"payload").expect("fits");
    let encoded = writer.finish();
    let mut reader = Reader::new(&encoded[..encoded.len() - 1]);
    assert!(reader.bytes().is_err());
}

#[test]
fn trailing_bytes_are_refused_so_encodings_are_unique() {
    let mut writer = Writer::new();
    writer.u8(1);
    let encoded = writer.finish();
    let mut extended = encoded.clone();
    extended.push(0);
    let mut reader = Reader::new(&extended);
    assert_eq!(reader.u8().expect("byte"), 1);
    assert!(reader.finish().is_err());
}
