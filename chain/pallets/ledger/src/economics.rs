// SPDX-License-Identifier: GPL-3.0-or-later
//! The economics the design claims, expressed as tests against the ratified parameter set.
//!
//! The important one is `self_farming_is_net_negative`: it is the argument that sender-pays plus a
//! same-identity ban removes the profit from a node that relays its own traffic.

use frame_support::assert_ok;
use meshline_chain_primitives::{hash::opaque_hash, EconomyConfig, NANO_PER_COIN};

use crate::{mock::*, settlement::EscrowSettlement, Economy, Pallet};

fn envelope(seed: u8) -> [u8; 32] {
    opaque_hash(&[&[seed]])
}

const RECIPIENT: [u8; 32] = [4u8; 32];

/// What the sender commits to on chain: the recipient key's commitment, never the key itself.
fn commitment() -> meshline_chain_primitives::Hash {
    meshline_chain_primitives::receipt::recipient_commitment(&RECIPIENT)
}

#[test]
fn the_fee_is_flat_plus_per_byte() {
    let cfg = EconomyConfig::ratified();
    assert_eq!(cfg.message_fee(0), cfg.msg_base_fee);
    assert_eq!(
        cfg.message_fee(1_000) - cfg.message_fee(999),
        cfg.msg_byte_fee
    );
}

#[test]
fn self_farming_is_net_negative() {
    // A node that pays for its own traffic and relays it through a second identity of its own:
    // it pays base + per-byte on every envelope, and earns at most `relay_rate × bytes` for the hop.
    let cfg = EconomyConfig::ratified();
    for bytes in [1u64, 1_024, 65_536, 1_048_576, 10 << 20] {
        let cost = cfg.message_fee(bytes as u32);
        let earn = cfg.relay_fee(bytes);
        assert!(
            earn < cost,
            "bytes={bytes} earn={earn} must be below cost={cost}"
        );
    }
}

#[test]
fn the_first_identity_earns_nothing_from_itself() {
    new_test_ext(&[1], 10 * NANO_PER_COIN).execute_with(|| {
        let before = Pallet::<Test>::balance_of(&1);
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(1),
            commitment(),
            4_096,
            2,
            1
        ));
        let epoch = Pallet::<Test>::epoch();
        // Same identity: refused outright.
        assert!(<Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(1),
            &1,
            &RECIPIENT,
            4_096,
            u128::MAX,
            epoch
        )
        .is_err());
        // A colluding second identity earns, but strictly less than the fee already paid.
        let mut economy = EconomyConfig::ratified();
        economy.single_source_share_bp = 10_000;
        Economy::<Test>::put(economy);
        let before_relay = Pallet::<Test>::balance_of(&2);
        let paid = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(1),
            &2,
            &RECIPIENT,
            4_096,
            u128::MAX,
            epoch,
        )
        .expect("second identity can claim");
        let earned = Pallet::<Test>::balance_of(&2) - before_relay;
        assert_eq!(paid.paid, earned);
        assert!(earned < before - Pallet::<Test>::balance_of(&1));
    });
}

#[test]
fn the_two_hop_budget_covers_exactly_two_hops() {
    new_test_ext(&[1, 2, 3], 10 * NANO_PER_COIN).execute_with(|| {
        let mut economy = EconomyConfig::ratified();
        economy.single_source_share_bp = 10_000;
        Economy::<Test>::put(economy);
        assert_ok!(crate::Pallet::<Test>::charge_message(
            &1,
            envelope(2),
            commitment(),
            8_192,
            2,
            0
        ));
        let epoch = Pallet::<Test>::epoch();
        for provider in [2, 3] {
            let paid = <Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
                &envelope(2),
                &provider,
                &RECIPIENT,
                8_192,
                u128::MAX,
                epoch,
            )
            .expect("hop paid");
            assert!(paid.paid > 0);
            assert_eq!(paid.withheld, 0);
        }
        // The third hop finds an empty relay budget rather than an unbounded subsidy.
        assert!(<Pallet<Test> as EscrowSettlement<AccountId>>::settle_relay(
            &envelope(2),
            &4,
            &RECIPIENT,
            8_192,
            u128::MAX,
            epoch
        )
        .is_err());
    });
}

#[test]
fn a_storage_escrow_holds_rent_not_fees() {
    new_test_ext(&[1], 10 * NANO_PER_COIN).execute_with(|| {
        let cfg = Economy::<Test>::get();
        let payer_before = Pallet::<Test>::balance_of(&1);
        assert_ok!(crate::Pallet::<Test>::charge_storage(
            &1,
            envelope(3),
            1 << 30,
            30
        ));
        let rent = cfg.storage_rent(1 << 30, 30);
        assert_eq!(payer_before - Pallet::<Test>::balance_of(&1), rent);
        assert_eq!(
            Pallet::<Test>::balance_of(&Pallet::<Test>::escrow_account()),
            rent
        );
        assert_eq!(<pallet_balances::Pallet<Test>>::free_balance(9_999), 0);
    });
}
