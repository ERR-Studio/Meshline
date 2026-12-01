# chain — pinned dependency train

The incentive chain does not float on a branch, and it does not take `polkadot-sdk` from git master.
Every polkadot-sdk crate in `chain/Cargo.toml` is pinned with `=` to the release train published as
**`polkadot-sdk 2611.0.0`**.

## Why a train and not a tag name

The upstream repository tags releases (e.g. `stable2611`) but the crates that ship to crates.io carry
their own versions; only the umbrella crate's version names the train. A sub-crate version bump with
no umbrella release — or the reverse — is exactly the drift we want to be unable to have, so the
umbrella's manifest is the source of truth and is re-checked whenever anything here changes.

## How the pinned set was derived

```sh
# 1. Download the umbrella manifest for the train.
curl -sSL https://static.crates.io/crates/polkadot-sdk/polkadot-sdk-2611.0.0.crate | tar xz
# 2. Read the versions it requires for every crate we use.
grep -A2 '^\[dependencies.frame-support\]' polkadot-sdk-2611.0.0/Cargo.toml
# 3. Copy those exact versions into [workspace.dependencies] in chain/Cargo.toml.
```

The current set, as recorded in `chain/Cargo.toml`:

| crate | version |
| --- | --- |
| frame-support | 50.0.0 |
| frame-system | 50.0.0 |
| frame-executive | 50.0.0 |
| pallet-balances | 52.0.0 |
| pallet-transaction-payment | 51.0.0 |
| pallet-timestamp | 50.0.0 |
| pallet-aura | 50.0.0 |
| sp-runtime | 50.0.0 |
| sp-io | 50.0.0 |
| sp-core | 44.0.0 |
| sp-api | 45.0.0 |
| sp-version | 48.0.0 |
| sp-genesis-builder | 0.26.0 |
| sp-consensus-aura | 0.51.0 |
| sp-genesis-builder / sp-inherents / sp-offchain | 0.26.0 / 45.0.0 / 45.0.0 |
| substrate-wasm-builder | 36.0.0 |

Third-party pins outside the train: `blake3 = 1.8.9` (the project hash fixed by ADR-0006),
`parity-scale-codec = 3.7.5`, `scale-info = 2.11.6`, `serde = 1`.

## Updating the train

1. Read the new umbrella manifest as above.
2. Change every `=` version to the new set **in one commit**; there is no partial move.
3. `cargo update -p <crate>` is not used: the manifest pins are the lockstep.
4. Run the chain job in CI; a green run is the acceptance.

`chain/Cargo.lock` is committed (B12): the chain is a distribution artifact, not a library.
