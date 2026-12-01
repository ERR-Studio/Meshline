// SPDX-License-Identifier: GPL-3.0-or-later
//! 打洞的成功、失败与回退时序——用确定性 NAT 模型断言，不靠真实网络碰运气。
//!
//! 这个文件验证 ADR-0004 的三个触发条件与「中继永不粘住」：直连超时 8 s、连续两次 DCUtR 失败、
//! 对称 NAT 端口随机化；以及中继建立之后每 10 分钟探测一次直连。真实打洞的接线（DCUtR 行为、
//! circuit relay、帧协议）由 `direct.rs`、`relay.rs`、`relay_down.rs` 里的进程内 swarm 验证。
//!
//! 模型是 [`meshline_internet::sim`]：**测试模型，不是网络实现**。

use std::time::Duration;

use meshline_internet::sim::{
    HOLE_PUNCH_FAILURE_LATENCY, NatProfile, PUNCH_LATENCY, RELAY_LATENCY, Scenario,
};
use meshline_internet::{DialPolicy, Path, Route, Trigger};

#[test]
fn a_successful_punch_stays_direct_and_never_touches_a_relay() {
    let session = Scenario::direct_only(NatProfile::FullCone, NatProfile::FullCone)
        .with_relay()
        .run();

    assert_eq!(session.route, Some(Route::Direct));
    assert_eq!(session.elapsed, PUNCH_LATENCY);
    assert_eq!(session.direct_attempts(), 1);
    assert!(!session.used_relay(), "an available relay must stay unused");
    assert_eq!(session.trigger, None);
}

#[test]
fn two_consecutive_hole_punch_failures_fall_back_to_the_relay() {
    let session = Scenario::direct_only(NatProfile::PortRestricted, NatProfile::PortRestricted)
        .with_relay()
        .run();

    assert_eq!(session.route, Some(Route::Relay));
    assert_eq!(
        session.trigger,
        Some(Trigger::HolePunchFailures { count: 2 }),
        "ADR-0004: two consecutive DCUtR failures, not one"
    );
    assert_eq!(session.direct_attempts(), 2);
    let failed_at = HOLE_PUNCH_FAILURE_LATENCY * 2;
    assert_eq!(
        session.elapsed,
        failed_at + RELAY_LATENCY,
        "the relay is dialled right after the second failure"
    );
    let attempts = &session.attempts;
    assert_eq!(attempts[0].path, Path::Direct);
    assert_eq!(attempts[0].at, HOLE_PUNCH_FAILURE_LATENCY);
    assert_eq!(attempts[1].at, failed_at);
    assert_eq!(attempts[2].path, Path::Relay);
    assert_eq!(attempts[2].at, session.elapsed);
}

#[test]
fn a_blocked_direct_dial_falls_back_after_the_eight_second_timeout() {
    let session = Scenario::direct_only(NatProfile::Blocking, NatProfile::FullCone)
        .with_relay()
        .run();

    assert_eq!(
        session.trigger,
        Some(Trigger::DirectTimeout),
        "a silent drop is a timeout, not a punch failure"
    );
    assert_eq!(session.direct_attempts(), 1);
    assert_eq!(
        session.elapsed,
        DialPolicy::ADR_0004.direct_timeout + RELAY_LATENCY
    );
    assert_eq!(session.route, Some(Route::Relay));
}

#[test]
fn symmetric_nat_falls_back_immediately_instead_of_wasting_the_timeout() {
    let session = Scenario::direct_only(NatProfile::Symmetric, NatProfile::FullCone)
        .with_relay()
        .run();

    assert_eq!(session.trigger, Some(Trigger::SymmetricNat));
    assert_eq!(session.route, Some(Route::Relay));
    assert!(
        session.elapsed < DialPolicy::ADR_0004.direct_timeout,
        "port randomisation is detected long before the 8 s timeout"
    );
    assert_eq!(
        session.elapsed,
        meshline_internet::sim::SYMMETRY_DETECTION + RELAY_LATENCY
    );
}

#[test]
fn a_punch_failure_without_any_relay_leaves_the_session_unconnected() {
    let session =
        Scenario::direct_only(NatProfile::PortRestricted, NatProfile::PortRestricted).run();

    assert_eq!(session.route, None, "no relay, no invented path");
    assert!(!session.used_relay());
    assert_eq!(
        session.trigger,
        Some(Trigger::HolePunchFailures { count: 2 }),
        "the trigger is still reported so the caller can explain the failure"
    );
}

#[test]
fn a_relay_appearing_later_never_becomes_mandatory() {
    let direct = Scenario::direct_only(NatProfile::FullCone, NatProfile::FullCone).run();
    let with_relay_later = Scenario::direct_only(NatProfile::FullCone, NatProfile::FullCone)
        .with_relay()
        .run();

    assert_eq!(direct.route, Some(Route::Direct));
    assert_eq!(with_relay_later.route, Some(Route::Direct));
    assert_eq!(
        with_relay_later.attempts, direct.attempts,
        "a relay that shows up later changes nothing about an established direct path"
    );
    assert!(!with_relay_later.used_relay());
}

#[test]
fn a_relay_session_probes_direct_and_switches_back_when_it_succeeds() {
    let session = Scenario::direct_only(NatProfile::PortRestricted, NatProfile::PortRestricted)
        .with_relay()
        .recovering()
        .run();

    assert_eq!(session.route, Some(Route::Direct), "relay is never sticky");
    let promoted_at = HOLE_PUNCH_FAILURE_LATENCY * 2 + RELAY_LATENCY;
    assert_eq!(
        session.elapsed,
        promoted_at + DialPolicy::ADR_0004.direct_probe_interval,
        "the switch-back happens on the first 10-minute probe, not before"
    );
    let probe = session.attempts.last().expect("a probe attempt");
    assert_eq!(probe.path, Path::Direct);
    assert_eq!(probe.at, session.elapsed);
}

#[test]
fn the_probe_interval_is_configurable_and_there_is_no_default_hidden_in_the_model() {
    let policy = DialPolicy::ADR_0004.with_direct_probe_interval(Duration::from_secs(30));
    let session = Scenario::direct_only(NatProfile::Symmetric, NatProfile::FullCone)
        .with_relay()
        .recovering()
        .with_policy(policy)
        .run();

    assert_eq!(session.route, Some(Route::Direct));
    assert_eq!(
        session.elapsed,
        meshline_internet::sim::SYMMETRY_DETECTION + RELAY_LATENCY + Duration::from_secs(30)
    );
}
