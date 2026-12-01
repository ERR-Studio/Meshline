// SPDX-License-Identifier: GPL-3.0-or-later
//! 通道装配的自检：帧上限与默认链路集合。

use super::{FRAME_HEADROOM, max_frame};

#[test]
fn the_frame_ceiling_fits_the_largest_sealed_bucket() {
    let largest = *meshline_crypto::seal::bucket::BUCKETS
        .last()
        .expect("a bucket table");
    assert!(
        max_frame() > largest + 1,
        "the frame must carry a sealed envelope plus the node's kind byte"
    );
    assert_eq!(max_frame(), largest + FRAME_HEADROOM);
}

#[test]
fn a_config_without_a_transport_section_names_only_the_internet() {
    let config = crate::config::NodeConfig::parse(
        "schema_version = 1\n[node]\nroles = [\"client\"]\ndata_dir = \"/tmp/x\"\n",
    )
    .expect("minimal config");
    assert_eq!(
        config.transport.enabled,
        vec![crate::config::ChannelName::Internet],
        "the default must be the set this build can actually assemble"
    );
}
