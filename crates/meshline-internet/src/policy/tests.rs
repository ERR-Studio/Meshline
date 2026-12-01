// SPDX-License-Identifier: GPL-3.0-or-later
//! 三个回退触发与探测节奏的逐条测试（ADR-0004）。

use super::*;

fn policy() -> PathPolicy {
    PathPolicy::new(DialPolicy::default())
}

#[test]
fn every_session_starts_direct() {
    assert_eq!(policy().route(), Route::Direct);
    assert_eq!(DIRECT_TRANSPORTS.len(), 2, "QUIC and TCP both get dialled");
}

#[test]
fn trigger_one_is_the_direct_dial_timeout_at_eight_seconds() {
    let mut policy = policy();
    assert_eq!(
        policy.on_direct_dial(Duration::from_secs(7), Duration::from_secs(7)),
        None
    );
    assert_eq!(
        policy.route(),
        Route::Direct,
        "7 s of dialling is not a timeout"
    );
    assert_eq!(
        policy.on_direct_dial(Duration::from_secs(8), DEFAULT_DIRECT_TIMEOUT),
        Some(Trigger::DirectTimeout)
    );
    assert_eq!(policy.route(), Route::Relay);
}

#[test]
fn trigger_two_is_two_consecutive_hole_punch_failures() {
    let mut policy = policy();
    assert_eq!(policy.on_hole_punch_failure(Duration::from_secs(1)), None);
    assert_eq!(
        policy.route(),
        Route::Direct,
        "one failure keeps trying directly"
    );
    assert_eq!(
        policy.on_hole_punch_failure(Duration::from_secs(2)),
        Some(Trigger::HolePunchFailures { count: 2 })
    );
    assert_eq!(policy.route(), Route::Relay);
}

#[test]
fn a_successful_punch_resets_the_failure_streak() {
    let mut policy = policy();
    assert_eq!(policy.on_hole_punch_failure(Duration::from_secs(1)), None);
    policy.on_direct_connection();
    assert_eq!(policy.failures(), 0);
    assert_eq!(policy.on_hole_punch_failure(Duration::from_secs(2)), None);
    assert_eq!(policy.route(), Route::Direct);
}

#[test]
fn trigger_three_is_symmetric_nat_randomisation() {
    let mut policy = policy();
    assert_eq!(
        policy.on_symmetric_nat(Duration::from_millis(10)),
        Some(Trigger::SymmetricNat)
    );
    assert_eq!(policy.route(), Route::Relay, "no further punching attempts");
}

#[test]
fn promotion_is_idempotent_and_reports_one_trigger() {
    let mut policy = policy();
    assert!(policy.on_symmetric_nat(Duration::ZERO).is_some());
    assert_eq!(policy.on_symmetric_nat(Duration::ZERO), None);
    assert_eq!(policy.on_hole_punch_failure(Duration::ZERO), None);
}

#[test]
fn a_relay_session_probes_direct_every_ten_minutes() {
    let mut policy = policy();
    let promoted_at = Duration::from_secs(3);
    policy.on_symmetric_nat(promoted_at);
    assert!(!policy.probe_due(Duration::from_secs(602)));
    assert!(policy.probe_due(promoted_at + DEFAULT_DIRECT_PROBE_INTERVAL));
    assert!(policy.probe_due(promoted_at + DEFAULT_DIRECT_PROBE_INTERVAL * 2));
}

#[test]
fn a_failed_probe_restarts_the_interval_instead_of_probing_constantly() {
    let mut policy = policy();
    policy.on_symmetric_nat(Duration::ZERO);
    let first = DEFAULT_DIRECT_PROBE_INTERVAL;
    assert!(policy.probe_due(first));
    assert_eq!(policy.on_direct_probe(first, false), None);
    assert!(!policy.probe_due(first + Duration::from_secs(1)));
    assert!(policy.probe_due(first + DEFAULT_DIRECT_PROBE_INTERVAL));
}

#[test]
fn relay_is_never_sticky() {
    let mut policy = policy();
    policy.on_symmetric_nat(Duration::ZERO);
    let probe_at = DEFAULT_DIRECT_PROBE_INTERVAL;
    assert!(policy.probe_due(probe_at));
    assert_eq!(policy.on_direct_probe(probe_at, true), Some(Route::Direct));
    assert_eq!(policy.route(), Route::Direct);
    assert!(
        !policy.probe_due(probe_at),
        "a direct session does not probe"
    );
}

#[test]
fn the_defaults_are_the_ones_adr_0004_ratified() {
    let defaults = DialPolicy::default();
    assert_eq!(defaults.direct_timeout, Duration::from_secs(8));
    assert_eq!(defaults.hole_punch_failures_before_relay, 2);
    assert_eq!(defaults.direct_probe_interval, Duration::from_secs(600));
    let tuned = defaults
        .with_direct_timeout(Duration::from_millis(250))
        .with_hole_punch_failures(3)
        .with_direct_probe_interval(Duration::from_secs(30));
    assert_eq!(tuned.direct_timeout, Duration::from_millis(250));
    assert_eq!(tuned.hole_punch_failures_before_relay, 3);
    assert_eq!(tuned.direct_probe_interval, Duration::from_secs(30));
}
