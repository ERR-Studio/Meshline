// SPDX-License-Identifier: GPL-3.0-or-later
//! `ErasurePolicy` 的校验与派生量。

use meshline_storage::ErasurePolicy;

#[test]
fn rejects_degenerate_policies() {
    assert!(ErasurePolicy::new(0, 4).is_err());
    assert!(ErasurePolicy::new(4, 0).is_err());
}

#[test]
fn rejects_policies_beyond_the_field() {
    assert!(ErasurePolicy::new(65_535, 2).is_err());
    assert!(ErasurePolicy::new(65_535, 1).is_ok());
    assert_eq!(
        ErasurePolicy::new(65_535, 1).expect("max").total_shards(),
        65_536
    );
}

#[test]
fn derives_reconstruction_and_loss_bounds() {
    let policy = ErasurePolicy::new(10, 4).expect("valid policy");
    assert_eq!(policy.total_shards(), 14);
    assert_eq!(policy.min_shards_to_reconstruct(), 10);
    assert_eq!(policy.max_tolerable_losses(), 4);
    assert!(policy.tolerates_losses(4));
    assert!(!policy.tolerates_losses(5));
    assert!((policy.space_amplification() - 1.4).abs() < f64::EPSILON * 8.0);
}
