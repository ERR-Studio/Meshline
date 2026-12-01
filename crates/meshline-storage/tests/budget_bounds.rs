//! 期限算术：父期限必须罩得住所有子期限。
//!
//! 这两个数是同一个问题的两半：每片有自己的预算（等回执 + 该片字节的传输时间，按重试次数乘），
//! 整份对象有一个兜底期限。父小于子，一次合法的搬运会在中途被掐掉，剩下的分片照样落到对端，
//! 却没有清单认领它们。这里把「父 ≥ 所有子之和」当成一条性质来测，而不是靠某个常数恰好够大。

use std::time::Duration;

use meshline_storage::{RequestPolicy, object_budget};

fn transfer(policy: RequestPolicy, ciphertext_len: u64, shards: u32) -> Duration {
    let per_shard_bytes = ciphertext_len / u64::from(shards.max(1));
    policy
        .budget_for(usize::try_from(per_shard_bytes).unwrap_or(usize::MAX))
        .saturating_mul(u32::from(policy.attempts.max(1)))
}

#[test]
fn the_object_deadline_covers_every_shard() {
    let cases: &[(u64, u32)] = &[
        (64, 7),
        (4 * 1024, 7),
        (1 << 20, 7),
        (32 << 20, 7),
        (32 << 20, 4),
        (0, 1),
        (u64::MAX / 4, 16),
    ];
    for policy in [
        RequestPolicy::BOUNDED,
        RequestPolicy {
            timeout: Duration::from_millis(50),
            attempts: 5,
        },
    ] {
        for &(len, shards) in cases {
            let children = transfer(policy, len, shards).saturating_mul(shards);
            assert!(
                object_budget(policy, len, shards) >= children,
                "object budget {len}/{shards} does not cover {children:?} of shard budgets"
            );
        }
    }
}

#[test]
fn a_bigger_object_gets_a_bigger_deadline() {
    let small = object_budget(RequestPolicy::BOUNDED, 1 << 20, 7);
    let large = object_budget(RequestPolicy::BOUNDED, 32 << 20, 7);
    assert!(large > small, "{large:?} should exceed {small:?}");
}
