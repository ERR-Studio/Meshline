// SPDX-License-Identifier: GPL-3.0-or-later
//! 期限算术：父期限必须罩得住所有子期限。
//!
//! 这两个数是同一个问题的两半：每片有自己的预算（等回执 + 该片字节的传输时间，按重试次数乘），
//! 整份对象有一个兜底期限。父小于子，一次合法的搬运会在中途被掐掉，剩下的分片照样落到对端，
//! 却没有清单认领它们。这里把「父 ≥ 所有子之和」当成一条性质来测。
//!
//! 子期限用的是**真实的条带划分**（片数与单片大小都来自 `stripe::plan`），不是「密文长度 ÷ 片数」：
//! 用错模型算出来的孩子永远比真实的小，测试就会替一个错公式作证。

use std::time::Duration;

use meshline_storage::remote::frame::OVERHEAD;
use meshline_storage::{ErasurePolicy, RequestPolicy, object_budget, stripe::plan};

fn slots(policy: ErasurePolicy) -> u64 {
    u64::from(policy.data_shards()) + u64::from(policy.parity_shards())
}

/// 所有分片各自的完整预算之和，按清单里真实的片数与单片大小算。
fn children(policy: RequestPolicy, erasure: ErasurePolicy, ciphertext_len: u64) -> Duration {
    let plan = plan(ciphertext_len, erasure).expect("a plannable object");
    // 子期限按**帧**算：分片字节加上帧头，这才是每次尝试真的推上链路的量。
    let one = policy
        .budget_for(plan.shard_size + OVERHEAD)
        .saturating_mul(u32::from(policy.attempts.max(1)));
    one.saturating_mul(u32::try_from(slots(erasure) * u64::from(plan.count)).expect("fits"))
}

#[test]
fn the_object_deadline_covers_every_shard() {
    let tiers = [
        ErasurePolicy::new(4, 3).expect("tier 1"),
        ErasurePolicy::new(6, 3).expect("tier 2"),
        ErasurePolicy::new(10, 4).expect("tier 3"),
    ];
    // 8 GiB 以上才把「帧头也要算进子期限」这条拉出来：小对象上那点字节被固定开销盖住了。
    let sizes = [
        0_u64,
        64,
        4 * 1024,
        1 << 20,
        32 << 20,
        200 << 20,
        12 << 30,
        64 << 30,
    ];
    let policies = [
        RequestPolicy::BOUNDED,
        RequestPolicy {
            timeout: Duration::from_millis(50),
            attempts: 5,
        },
    ];
    for erasure in tiers {
        for len in sizes {
            for policy in policies {
                let need = children(policy, erasure, len);
                let parent = object_budget(policy, erasure, len);
                assert!(
                    parent >= need,
                    "object budget {len} B under a {}-shard tier is {parent:?}, shard budgets sum to {need:?}",
                    slots(erasure)
                );
            }
        }
    }
}

#[test]
fn the_case_set_covers_a_multi_stripe_object() {
    // 单条带的算术错得最隐蔽：`len / (k+m)` 与真实单片大小在小对象上只差档位，多条带才拉开。
    let erasure = ErasurePolicy::new(4, 3).expect("tier 1");
    let plan = plan(200 << 20, erasure).expect("plannable");
    assert!(
        plan.count > 1,
        "the multi-stripe case is missing from the table"
    );
    assert!(
        plan.shard_size > 1 << 20,
        "a big object should get big shards"
    );
}

#[test]
fn a_bigger_object_gets_a_bigger_deadline() {
    let erasure = ErasurePolicy::new(4, 3).expect("tier 1");
    let small = object_budget(RequestPolicy::BOUNDED, erasure, 1 << 20);
    let large = object_budget(RequestPolicy::BOUNDED, erasure, 32 << 20);
    assert!(large > small, "{large:?} should exceed {small:?}");
}
