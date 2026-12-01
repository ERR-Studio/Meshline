// SPDX-License-Identifier: GPL-3.0-or-later
//! Proof-of-data-possession: anchoring, committing, challenging, and the penalty ladder.

use codec::Encode;
use frame_support::{assert_noop, assert_ok, BoundedVec};
use meshline_chain_primitives::{leaf_hash, merkle_root, pdp, sibling_path, EconomyConfig, Hash};
use sp_core::{ed25519, Pair};

use crate::{
    mock::*, types::ShardAnchor, verifier, Datasets, Error, LastProof, Pallet, Revoked, Rules,
};

/// The writer that hands shards over and pays their rent.
const WRITER: u64 = 5;

fn chunk_bytes(shard: u32, leaf: u32) -> alloc::vec::Vec<u8> {
    let mut out = alloc::vec![0u8; 64];
    out[0..4].copy_from_slice(&shard.to_le_bytes());
    out[4..8].copy_from_slice(&leaf.to_le_bytes());
    out[63] = (shard.wrapping_add(leaf) % 251) as u8;
    out
}

struct Dataset {
    shards: u32,
    chunks: u32,
    roots: alloc::vec::Vec<Hash>,
}

fn build_dataset(shards: u32, chunks: u32) -> Dataset {
    let roots = (0..shards)
        .map(|shard| {
            let leaves: alloc::vec::Vec<Hash> = (0..chunks)
                .map(|leaf| leaf_hash(u64::from(leaf), &chunk_bytes(shard, leaf)))
                .collect();
            merkle_root(&leaves)
        })
        .collect();
    Dataset {
        shards,
        chunks,
        roots,
    }
}

fn anchor_with(
    writer: &ed25519::Pair,
    provider: u64,
    index: u32,
    root: Hash,
    chunks: u32,
) -> [u8; 64] {
    let anchor = ShardAnchor {
        writer: writer.public().0,
        index,
        root,
        chunks,
        confirmed: false,
    };
    *writer
        .sign(&verifier::anchor_digest(&provider.encode(), &anchor))
        .as_ref()
}

/// Set up a provider with a committed dataset, and a writer who pre-paid its rent.
fn provider_with_dataset(who: u64) -> Dataset {
    start_epoch();
    assert_ok!(crate::Pallet::<Test>::add_storage_bond(&who, 1));
    let dataset = build_dataset(2, 4);
    let writer = ed25519::Pair::from_seed(&[9u8; 32]);
    for index in 0..dataset.shards {
        let signature = anchor_with(
            &writer,
            who,
            index,
            dataset.roots[index as usize],
            dataset.chunks,
        );
        assert_ok!(crate::Pallet::<Test>::anchor(
            &who,
            index,
            dataset.roots[index as usize],
            dataset.chunks,
            &writer.public().0,
            &signature,
        ));
        assert_ok!(crate::Pallet::<Test>::confirm(&who, index));
    }
    assert_ok!(crate::Pallet::<Test>::commit(
        &who,
        dataset.shards,
        dataset.chunks
    ));
    // The writer pre-pays rent against the set root the provider just committed; answering the
    // challenge is what releases a day of it.
    let set_root = merkle_root(&dataset.roots);
    assert_ok!(crate::mock::Ledger::record_storage_write(
        RuntimeOrigin::signed(WRITER),
        set_root,
        32 * 1_024,
        7
    ));
    dataset
}

/// The seed the chain stored, which is what the provider must answer against.
fn chain_seed() -> Hash {
    let hash = crate::ChallengeSeed::<Test>::get().expect("the epoch close seeds the challenge");
    let mut out = [0u8; 32];
    out.copy_from_slice(hash.as_ref());
    out
}

/// Advance into a new epoch so the chain has written a seed, without auditing anyone.
fn start_epoch() {
    close_epoch();
}

fn proofs_for(who: u64, challenge_block: &Hash, dataset: &Dataset) -> crate::pallet::ProofsOf {
    let seed = pdp::challenge_seed(challenge_block, &who.encode());
    let samples = pdp::samples(
        &seed,
        dataset.shards,
        dataset.chunks,
        Rules::<Test>::get().pdp_samples,
    );
    let mut proofs = alloc::vec::Vec::new();
    for sample in samples {
        let leaves: alloc::vec::Vec<Hash> = (0..dataset.chunks)
            .map(|leaf| leaf_hash(u64::from(leaf), &chunk_bytes(sample.shard, leaf)))
            .collect();
        proofs.push(crate::ShardProof {
            shard: sample.shard,
            leaf: sample.leaf,
            chunk: BoundedVec::try_from(chunk_bytes(sample.shard, sample.leaf)).expect("fits"),
            leaf_path: BoundedVec::try_from(
                sibling_path(&leaves, sample.leaf as usize).expect("in range"),
            )
            .expect("path fits"),
            shard_path: BoundedVec::try_from(
                sibling_path(&dataset.roots, sample.shard as usize).expect("in range"),
            )
            .expect("path fits"),
        });
    }
    BoundedVec::try_from(proofs).expect("within MAX_SHARDS")
}

#[test]
fn the_committed_root_is_derived_from_the_writer_signed_anchors() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        let dataset = provider_with_dataset(1);
        let committed = Datasets::<Test>::get(1).expect("committed");
        assert_eq!(committed.set_root, merkle_root(&dataset.roots));
        assert_eq!(committed.shards, 2);
        assert_eq!(committed.chunks, 4);
    });
}

#[test]
fn an_anchor_without_the_writers_signature_is_refused() {
    new_test_ext(&[1]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 1));
        let writer = ed25519::Pair::from_seed(&[4u8; 32]);
        let root = [3u8; 32];
        let signature = anchor_with(&writer, 1, 0, root, 4);
        assert_noop!(
            crate::Pallet::<Test>::anchor(&1, 0, [7u8; 32], 4, &writer.public().0, &signature),
            Error::<Test>::AnchorSignatureInvalid
        );
    });
}

#[test]
fn committing_without_an_ack_is_refused() {
    new_test_ext(&[1]).execute_with(|| {
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 1));
        let writer = ed25519::Pair::from_seed(&[9u8; 32]);
        let signature = anchor_with(&writer, 1, 0, [1u8; 32], 4);
        assert_ok!(crate::Pallet::<Test>::anchor(
            &1,
            0,
            [1u8; 32],
            4,
            &writer.public().0,
            &signature
        ));
        assert_noop!(
            crate::Pallet::<Test>::commit(&1, 1, 4),
            Error::<Test>::ShardNotConfirmed
        );
    });
}

#[test]
fn an_honest_answer_is_accepted() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        let dataset = provider_with_dataset(1);
        let epoch = Pallet::<Test>::epoch_now();
        let proofs = proofs_for(1, &chain_seed(), &dataset);
        assert_ok!(crate::Pallet::<Test>::verify_challenge(&1, epoch, &proofs));
        assert_eq!(LastProof::<Test>::get(1), Some(epoch));
    });
}

#[test]
fn a_forged_chunk_is_refused() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        let dataset = provider_with_dataset(1);
        let epoch = Pallet::<Test>::epoch_now();
        let mut proofs = proofs_for(1, &chain_seed(), &dataset);
        let first = proofs.get_mut(0).expect("has samples");
        first.chunk = BoundedVec::try_from(alloc::vec![0xAA; 64]).expect("fits");
        assert_noop!(
            crate::Pallet::<Test>::verify_challenge(&1, epoch, &proofs),
            Error::<Test>::ProofInvalid
        );
    });
}

#[test]
fn three_absences_cost_a_tenth_of_the_bond() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        provider_with_dataset(1);
        let held = Pallet::<Test>::held(&1);
        for _ in 0..3 {
            close_epoch();
        }
        assert_eq!(crate::Absences::<Test>::get(1).len(), 3);
        assert_eq!(Pallet::<Test>::held(&1), held - held / 10);
        assert!(!Revoked::<Test>::contains_key(1));
    });
}

#[test]
fn five_absences_cost_the_rest_and_the_capacity() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        provider_with_dataset(1);
        for _ in 0..5 {
            close_epoch();
        }
        assert_eq!(crate::Absences::<Test>::get(1).len(), 5);
        assert_eq!(Pallet::<Test>::held(&1), 0);
        assert!(Revoked::<Test>::contains_key(1));
    });
}

#[test]
fn answering_does_not_earn_an_absence() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        let dataset = provider_with_dataset(1);
        close_epoch();
        let epoch = Pallet::<Test>::epoch_now();
        let proofs = proofs_for(1, &chain_seed(), &dataset);
        assert_ok!(crate::Pallet::<Test>::verify_challenge(&1, epoch, &proofs));
        close_epoch();
        assert!(crate::Absences::<Test>::get(1).iter().all(|e| *e != epoch));
    });
}

#[test]
fn a_proof_for_the_wrong_epoch_is_refused() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        let dataset = provider_with_dataset(1);
        let epoch = Pallet::<Test>::epoch_now();
        let proofs = proofs_for(1, &chain_seed(), &dataset);
        assert_noop!(
            crate::Pallet::<Test>::verify_challenge(&1, epoch + 1, &proofs),
            Error::<Test>::ChallengeEpochMismatch
        );
    });
}

#[test]
fn a_second_answer_in_the_same_epoch_is_refused() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        let dataset = provider_with_dataset(1);
        let epoch = Pallet::<Test>::epoch_now();
        let proofs = proofs_for(1, &chain_seed(), &dataset);
        assert_ok!(crate::Pallet::<Test>::verify_challenge(&1, epoch, &proofs));
        // Rent is per committed day, so the same valid answer must not unlock a second day.
        assert_noop!(
            crate::Pallet::<Test>::verify_challenge(&1, epoch, &proofs),
            Error::<Test>::AlreadyProved
        );
    });
}

#[test]
fn a_proof_the_ledger_cannot_pay_still_counts() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        // The provider is its own writer, so the escrow refuses to pay it; that must not turn an
        // honest answer into an absence.
        let dataset = provider_with_dataset(WRITER);
        let epoch = Pallet::<Test>::epoch_now();
        let proofs = proofs_for(WRITER, &chain_seed(), &dataset);
        assert_ok!(crate::Pallet::<Test>::verify_challenge(
            &WRITER, epoch, &proofs
        ));
        assert_eq!(LastProof::<Test>::get(WRITER), Some(epoch));
        close_epoch();
        assert!(crate::Absences::<Test>::get(WRITER).is_empty());
    });
}

#[test]
fn withdrawing_a_storage_bond_ends_the_storage_obligation() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        let dataset = provider_with_dataset(1);
        assert_ok!(crate::Pallet::<Test>::begin_unbond(&1));
        advance(EconomyConfig::ratified().unbond_cooldown_secs);
        assert_ok!(crate::Pallet::<Test>::withdraw(&1));
        // No bond, no dataset: nothing to prove, so the answer is refused and no rent is released.
        assert!(Datasets::<Test>::get(1).is_none());
        let epoch = Pallet::<Test>::epoch_now();
        let proofs = proofs_for(1, &chain_seed(), &dataset);
        assert_noop!(
            crate::Pallet::<Test>::verify_challenge(&1, epoch, &proofs),
            Error::<Test>::NoDataset
        );
        close_epoch();
        assert!(crate::Absences::<Test>::get(1).is_empty());
    });
}

#[test]
fn commit_and_challenge_agree_on_how_much_capacity_a_dataset_needs() {
    new_test_ext(&[1, WRITER]).execute_with(|| {
        // Two shards of 1,048,576 chunks is 8 GiB, past the 4 GiB where a u32 product saturates. The
        // bond is 4 GiB, so commit must refuse it rather than admit a dataset it will later reject.
        assert_ok!(crate::Pallet::<Test>::add_storage_bond(&1, 4));
        let writer = ed25519::Pair::from_seed(&[9u8; 32]);
        for index in 0..2u32 {
            let root = [index as u8 + 1; 32];
            let signature = anchor_with(&writer, 1, index, root, 1_048_576);
            assert_ok!(crate::Pallet::<Test>::anchor(
                &1,
                index,
                root,
                1_048_576,
                &writer.public().0,
                &signature
            ));
            assert_ok!(crate::Pallet::<Test>::confirm(&1, index));
        }
        assert_noop!(
            crate::Pallet::<Test>::commit(&1, 2, 1_048_576),
            Error::<Test>::BondTooSmall
        );
    });
}
