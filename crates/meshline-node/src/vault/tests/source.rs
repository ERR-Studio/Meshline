// SPDX-License-Identifier: GPL-3.0-or-later
//! 口令的来源：文件描述符读进来的一行，与调用方直接给的一串。
//!
//! 两条都绕开终端提示，也都只负责「把口令交到同一条 Argon2id 路径上」——派生、检查值与错误类型
//! 不因为是 fd 而变。

use super::super::source::Source;
#[cfg(unix)]
use super::super::source::read_fd;
use super::TEST_PASSPHRASE;
#[cfg(unix)]
use super::temp;
#[cfg(unix)]
use std::os::fd::AsRawFd;

#[cfg(unix)]
#[test]
fn a_descriptor_loses_its_trailing_newline() {
    let dir = temp("fd-trim");
    let path = dir.join("pass");
    std::fs::write(&path, format!("{TEST_PASSPHRASE}\n")).expect("write a passphrase file");
    let file = std::fs::File::open(&path).expect("open the passphrase file");
    assert_eq!(
        read_fd(file.as_raw_fd()).expect("the descriptor reads"),
        TEST_PASSPHRASE
    );
}

#[cfg(unix)]
#[test]
fn a_descriptor_that_is_not_open_is_refused() {
    assert!(read_fd(-1).is_err(), "a negative descriptor is not one");
    assert!(
        read_fd(9999).is_err(),
        "a closed descriptor is not a source"
    );
}

#[cfg(unix)]
#[test]
fn an_oversized_descriptor_is_refused() {
    let dir = temp("fd-long");
    let path = dir.join("pass");
    std::fs::write(&path, "x".repeat(5000)).expect("write a long passphrase file");
    let file = std::fs::File::open(&path).expect("open the passphrase file");
    assert!(
        read_fd(file.as_raw_fd()).is_err(),
        "anything past 4 KiB is not a passphrase"
    );
}

#[test]
fn a_supplied_passphrase_skips_the_prompt() {
    let source = Source::Supplied(TEST_PASSPHRASE);
    assert_eq!(
        source.existing().expect("an existing passphrase"),
        TEST_PASSPHRASE
    );
    assert_eq!(source.fresh().expect("a new passphrase"), TEST_PASSPHRASE);
    // 新的要够长；既有的不查长度（老库的口令可能按旧策略设的）。
    assert!(Source::Supplied("short").fresh().is_err());
    assert!(Source::Supplied("short").existing().is_ok());
}
