// SPDX-License-Identifier: GPL-3.0-or-later
//! Storage proof of data possession: anchoring, committing, challenging, and the penalty ladder.
//!
//! The challenge seed comes from the epoch's block hash (ADR-0007 §2), so any full node can
//! recompute which chunks were asked for with no auditor in the loop. The provider answers with the
//! chunk plus two Merkle paths: chunk → shard root, shard root → dataset root.

use codec::Encode;
use frame_support::{ensure, pallet_prelude::DispatchResult, BoundedVec};
use meshline_chain_primitives::{compute_root, leaf_hash, merkle_root, pdp, verify_path, Hash};

use pallet_meshline_ledger::settlement::EscrowSettlement;

use crate::{
    types::{AnchorSigner, ShardAnchor, ShardProof, MAX_SHARDS},
    verifier, Absences, ChallengeSeed, CurrentEpoch, Datasets, Error, Event, LastProof, Pallet,
    Providers, Revoked, Rules,
};

impl<T: crate::Config> Pallet<T> {
    /// Keep the provider list bounded; the epoch close iterates it.
    pub(crate) fn add_provider(who: &T::AccountId) -> DispatchResult {
        Providers::<T>::try_mutate(|providers| {
            if providers.contains(who) {
                return Ok(());
            }
            providers
                .try_push(who.clone())
                .map_err(|_| Error::<T>::TooManyProviders)
        })
        .map_err(Into::into)
    }

    /// Drop an account from the audited provider list, so retiring never exhausts the bound.
    pub(crate) fn remove_provider(who: &T::AccountId) {
        Providers::<T>::mutate(|providers| {
            providers.retain(|provider| provider != who);
        });
    }

    /// Record a writer-signed shard handoff.
    pub(crate) fn anchor(
        provider: &T::AccountId,
        index: u32,
        root: Hash,
        chunks: u32,
        signer: &AnchorSigner,
        signature: &[u8; 64],
    ) -> DispatchResult {
        Self::ensure_storage_capacity(provider, 1)?;
        ensure!(
            chunks > 0 && chunks <= crate::types::MAX_CHUNKS_PER_SHARD,
            Error::<T>::BondTooSmall
        );
        let anchor = ShardAnchor {
            writer: *signer,
            index,
            root,
            chunks,
            confirmed: false,
        };
        ensure!(
            verifier::verify_anchor(&provider.encode(), signer, &anchor, signature),
            Error::<T>::AnchorSignatureInvalid
        );
        crate::Anchors::<T>::insert(provider, index, anchor);
        Self::deposit_event(Event::ShardAnchored {
            provider: provider.clone(),
            index,
            chunks,
        });
        Ok(())
    }

    /// The provider acknowledges the handoff, which is what makes the shard part of its dataset.
    pub(crate) fn confirm(provider: &T::AccountId, index: u32) -> DispatchResult {
        crate::Anchors::<T>::try_mutate(provider, index, |maybe| -> DispatchResult {
            let anchor = maybe.as_mut().ok_or(Error::<T>::ShardMissing)?;
            anchor.confirmed = true;
            Ok(())
        })?;
        Self::deposit_event(Event::ShardConfirmed {
            provider: provider.clone(),
            index,
        });
        Ok(())
    }

    /// Commit the dataset root computed from this provider's confirmed anchors.
    ///
    /// The provider does not supply the root: the chain derives it from the writer-signed anchors,
    /// so a commitment cannot describe shards nobody handed over.
    pub(crate) fn commit(provider: &T::AccountId, shards: u32, chunks: u32) -> DispatchResult {
        ensure!(
            shards > 0 && shards <= MAX_SHARDS,
            Error::<T>::TooManyShards
        );
        ensure!(chunks > 0, Error::<T>::BondTooSmall);
        // 64-bit on purpose: a u32 product saturates at 4 GiB, which would let a provider commit a
        // dataset it bonded for and then fail the same check at challenge time.
        Self::ensure_storage_capacity(provider, Self::gib_for(shards, chunks))?;
        let mut roots = alloc::vec::Vec::with_capacity(shards as usize);
        for index in 0..shards {
            let anchor =
                crate::Anchors::<T>::get(provider, index).ok_or(Error::<T>::ShardMissing)?;
            ensure!(anchor.confirmed, Error::<T>::ShardNotConfirmed);
            ensure!(anchor.chunks == chunks, Error::<T>::DatasetMismatch);
            roots.push(anchor.root);
        }
        let set_root = merkle_root(&roots);
        let epoch = Self::epoch_now();
        Datasets::<T>::insert(
            provider,
            crate::types::DatasetCommitment {
                set_root,
                shards,
                chunks,
                epoch,
            },
        );
        Self::deposit_event(Event::DatasetCommitted {
            provider: provider.clone(),
            shards,
            chunks,
        });
        Ok(())
    }

    /// Verify one epoch's challenge answer.
    pub(crate) fn verify_challenge(
        provider: &T::AccountId,
        epoch: u32,
        proofs: &crate::pallet::ProofsOf,
    ) -> DispatchResult {
        let dataset = Datasets::<T>::get(provider).ok_or(Error::<T>::NoDataset)?;
        ensure!(
            epoch == Self::epoch_now(),
            Error::<T>::ChallengeEpochMismatch
        );
        // One answer per epoch: rent is per committed day, so a resubmitted answer must not unlock
        // another day's payment.
        ensure!(
            LastProof::<T>::get(provider) != Some(epoch),
            Error::<T>::AlreadyProved
        );
        // Only a bonded, unrevoked provider may earn rent, exactly as `anchor` requires; a withdrawn
        // or revoked account has nothing at stake.
        Self::ensure_storage_capacity(provider, Self::dataset_gib(&dataset))?;
        let block_seed = ChallengeSeed::<T>::get().ok_or(Error::<T>::ChallengeEpochMismatch)?;
        let seed = pdp::challenge_seed(&seed_bytes::<T>(&block_seed), &provider.encode());
        let expected = pdp::samples(
            &seed,
            dataset.shards,
            dataset.chunks,
            Rules::<T>::get().pdp_samples,
        );
        ensure!(
            proofs.len() == expected.len(),
            Error::<T>::ProofCountMismatch
        );
        for (sample, proof) in expected.iter().zip(proofs.iter()) {
            ensure!(
                proof.shard == sample.shard && proof.leaf == sample.leaf,
                Error::<T>::ProofCountMismatch
            );
            Self::check_sample(&dataset, sample, proof)?;
        }
        LastProof::<T>::insert(provider, epoch);
        Self::prune_absences(provider, epoch);
        // Answering the challenge is what unlocks a day of rent. A payment that cannot be made (no
        // rental, exhausted days, the provider is its own writer) is reported but never penalised:
        // the proof still counts, so the provider is not marked absent for the chain's own failure.
        if <T::Ledger as EscrowSettlement<T::AccountId>>::settle_storage(
            &dataset.set_root,
            provider,
        )
        .is_err()
        {
            Self::deposit_event(Event::RentUnpaid {
                provider: provider.clone(),
                shard_root: dataset.set_root,
            });
        }
        Self::deposit_event(Event::ProofAccepted {
            provider: provider.clone(),
            epoch,
        });
        Ok(())
    }

    fn dataset_gib(dataset: &crate::types::DatasetCommitment) -> u32 {
        Self::gib_for(dataset.shards, dataset.chunks)
    }

    /// Storage GiB a shard set occupies, rounded up, saturating at `u32::MAX`.
    fn gib_for(shards: u32, chunks: u32) -> u32 {
        let bytes = u64::from(shards)
            .saturating_mul(u64::from(chunks))
            .saturating_mul(4_096);
        u32::try_from(bytes.div_ceil(1 << 30)).unwrap_or(u32::MAX)
    }

    fn check_sample(
        dataset: &crate::types::DatasetCommitment,
        sample: &pdp::Sample,
        proof: &ShardProof,
    ) -> DispatchResult {
        let leaf = leaf_hash(u64::from(proof.leaf), &proof.chunk);
        let shard_root = compute_root(
            u64::from(dataset.chunks),
            u64::from(proof.leaf),
            &leaf,
            &proof.leaf_path,
        )
        .ok_or(Error::<T>::ProofInvalid)?;
        ensure!(
            verify_path(
                &dataset.set_root,
                u64::from(dataset.shards),
                u64::from(sample.shard),
                &shard_root,
                &proof.shard_path,
            ),
            Error::<T>::ProofInvalid
        );
        Ok(())
    }

    /// Close every epoch that has passed since the last block, recording who did not answer.
    pub(crate) fn maybe_close_epoch() -> frame_support::weights::Weight {
        let now = Self::epoch_now();
        let closed = CurrentEpoch::<T>::get();
        if now <= closed {
            return crate::weights::epoch_close();
        }
        if closed == 0 {
            // The chain only audits epochs it has seen: the first block that finds the counter at
            // zero starts it at the current epoch instead of retroactively penalising everyone.
            CurrentEpoch::<T>::put(now);
            ChallengeSeed::<T>::put(frame_system::Pallet::<T>::parent_hash());
            return crate::weights::epoch_close();
        }
        // A long gap is capped at the ladder's window, so one wake-up cannot sweep an unbounded
        // number of epochs into a single block.
        let window = Rules::<T>::get().long_penalty.window_epochs;
        let from = closed.max(now.saturating_sub(window));
        let providers = Providers::<T>::get();
        for provider in providers.iter() {
            // Only storage obligations are audited: a relay-only or activation-only account has
            // nothing to prove, and punishing it would break the independent relay role (C-INC-1).
            if !Datasets::<T>::contains_key(provider) {
                continue;
            }
            let answered = LastProof::<T>::get(provider);
            let missed: alloc::vec::Vec<u32> = (from..now)
                .filter(|epoch| answered.is_none_or(|last| *epoch > last))
                .collect();
            for epoch in missed {
                Self::record_absence(provider, epoch);
            }
        }
        CurrentEpoch::<T>::put(now);
        // Re-seed from a block the provider did not author, so yesterday's sample set is worthless.
        ChallengeSeed::<T>::put(frame_system::Pallet::<T>::parent_hash());
        // Pay the closing epoch's reward by verified capacity (ADR-0003 §2), on its own counter so a
        // quiet chain cannot skip a decay tier.
        let index = crate::EmissionEpoch::<T>::get();
        crate::EmissionEpoch::<T>::put(index.saturating_add(1));
        // The curve runs on its own index; eligibility is judged in the challenge epoch the proofs
        // and absences are recorded in.
        let paid = Self::distribute_emission(index, now);
        crate::weights::epoch_close().saturating_add(paid)
    }

    fn record_absence(provider: &T::AccountId, epoch: u32) {
        Self::prune_absences(provider, epoch);
        Absences::<T>::mutate(provider, |list| {
            let _ = list.try_push(epoch);
        });
        Self::deposit_event(Event::AbsenceRecorded {
            provider: provider.clone(),
            epoch,
        });
        Self::apply_ladder(provider, epoch);
    }

    /// Drop absences older than the longest ladder window.
    fn prune_absences(provider: &T::AccountId, epoch: u32) {
        let window = Rules::<T>::get().long_penalty.window_epochs;
        let horizon = epoch.saturating_sub(window);
        Absences::<T>::mutate(provider, |list| {
            let kept: alloc::vec::Vec<u32> =
                list.iter().copied().filter(|e| *e >= horizon).collect();
            *list = BoundedVec::truncate_from(kept);
        });
    }

    /// Apply a rung of the penalty ladder exactly when it is first crossed.
    fn apply_ladder(provider: &T::AccountId, epoch: u32) {
        let rules = Rules::<T>::get();
        let absences = Absences::<T>::get(provider);
        let short = &rules.short_penalty;
        let long = &rules.long_penalty;
        let in_short = absences
            .iter()
            .filter(|e| **e + short.window_epochs >= epoch)
            .count() as u32;
        let bond = crate::Bonds::<T>::get(provider);
        let held = Self::bond_value(&bond);
        if absences.len() as u32 == long.absences {
            let taken = Self::slash(provider, held * u128::from(long.slash_bp) / 10_000);
            if long.revokes_capacity {
                Revoked::<T>::insert(provider, ());
            }
            Self::deposit_event(Event::Slashed {
                provider: provider.clone(),
                amount: taken,
                revoked: long.revokes_capacity,
            });
        } else if in_short == short.absences {
            let taken = Self::slash(provider, held * u128::from(short.slash_bp) / 10_000);
            Self::deposit_event(Event::Slashed {
                provider: provider.clone(),
                amount: taken,
                revoked: false,
            });
        }
    }
}

/// Squeeze the chain's block hash into the primitive hash type.
///
/// `frame_system::Config::Hash` is an opaque 32-byte hash in practice; the runtime sets it to
/// `BlakeTwo256`, so the copy is exact. A shorter hash would be zero-padded rather than rejected,
/// which still yields a seed the provider did not choose.
fn seed_bytes<T: frame_system::Config>(block_hash: &<T as frame_system::Config>::Hash) -> Hash {
    let mut out = [0u8; 32];
    let source = block_hash.as_ref();
    let take = source.len().min(32);
    out[..take].copy_from_slice(&source[..take]);
    out
}
