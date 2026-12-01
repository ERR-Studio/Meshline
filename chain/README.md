# chain — the Meshline incentive chain

A Substrate (Polkadot SDK / FRAME) chain that holds what `docs/PROPOSAL.md` §「激励层」 and
§「初始 coin 发行」 require to be on a ledger: balances, the three kinds of contribution record, the
soft-delete trace, and the genesis premine with its staged treasury release.

It is a **separate Cargo workspace** that the root manifest `exclude`s. That is what keeps
`C-ROLE-1` / `C-ROLE-2` literal: a root `cargo build` still produces exactly one executable,
`meshline-node`. See ADR-0008 and `docs/PROJECT-CONSTRAINTS.md` B13.

## Layout

| crate | what it holds |
| --- | --- |
| `primitives` | the hash and Merkle shapes of ADR-0007, the challenge sampler, receipt leaves, and the one documented config type per policy area |
| `pallets/ledger` | balances side: fee charging, per-envelope escrow, custody/storage rents, the tombstones, and the settlement seam |
| `pallets/contribution` | proof of contribution: writer-signed shard anchors, Merkle-PDP challenges, relay receipt batches, bonds, absences and slashing |
| `pallets/foundation-treasury` | genesis premine, the 24/72-month release curve with the 2% cap, purpose whitelist, 3-of-5 → 4-of-7 control transition |
| `runtime` | `construct_runtime!` assembly, genesis wiring, runtime APIs |

## Pins

Every polkadot-sdk crate is pinned with `=` to one release train; `VERSIONS.md` records the train and
how to re-derive the set. Do not float on a branch or on git master.

## Building

```sh
cd chain
SKIP_WASM_BUILD=1 cargo test --workspace     # unit tests only, no wasm
cargo build --release -p meshline-chain-runtime   # builds the runtime's wasm blob
```

`CARGO_BUILD_JOBS=2` is the safe setting on a 4 vCPU / 16 GB machine; a wasm link step will be
OOM-killed at higher parallelism on smaller hosts.

## Not here yet

`chain/node` — the dev node — is not in this PR. Everything the node needs is in place (the runtime
builds its wasm blob, the runtime APIs are implemented, genesis is wired), but wiring
`sc-service`/`sc-cli` with Aura authoring is its own chunk of work and was deliberately kept out so
this PR stays reviewable. The remaining work is: a chain spec builder, `new_partial` with
`WasmExecutor`, Aura import queue and authorship, and `--dev` defaults. Until then the runtime is run
and tested through the pallet mocks and the runtime genesis tests.
