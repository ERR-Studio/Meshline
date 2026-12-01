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

## The node

`chain/node` is an `sc-service` node: Aura authors blocks, GRANDPA finalizes them, and the RPC server
serves `system`, `chain`, `state` and `author`.

**The root binary count rule still holds, literally.** This whole directory is `exclude`d from the
root manifest (`docs/PROJECT-CONSTRAINTS.md` B13), so a root `cargo build` still produces exactly one
executable, `meshline-node` (`C-ROLE-1` / `C-ROLE-2`). The node here builds to `meshline-chain-node`
from `chain/`, and it is not part of any Meshline release; it is the software a validator runs.

### Run it

```sh
cd chain
cargo build -p meshline-chain-node            # also builds the runtime's wasm blob
target/debug/meshline-chain-node --dev --alice --tmp
```

`--dev` selects the development chain spec (`chain/node/src/chain_spec.rs`): one Aura and one GRANDPA
authority (Alice), five funded dev accounts, a 3-of-5 dev treasury, and the ratified economic
parameters inherited from the runtime's genesis defaults. `--tmp` keeps the database in a temporary
directory, so every run starts from genesis. The JSON-RPC endpoint is `http://127.0.0.1:9944`
(WebSocket on the same port).

```sh
# health, the chain's name, the best header
curl -s -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"chain_getHeader","params":[]}' http://127.0.0.1:9944
# the spec as JSON, for a network whose genesis is a file rather than a build
target/debug/meshline-chain-node export-chain-spec --chain dev --raw
```

### The smoke path, in one command

```sh
cd chain && bash scripts/smoke.sh
```

The script starts a dev node on a free port, waits for block 1, signs one `Ledger::send_message` from
Alice and submits it with `author_submitExtrinsic`, waits for the block that includes it, decodes that
block's `System::Events` and prints the block number and the `MessageCharged` event:

```
smoke: node is producing blocks (at #2)
block #3 carries the charge
event: Ledger::MessageCharged { payer: …, envelope: 0x1111…, fee: 110240, bytes: 4096, escrowed: … }
smoke: ok — the dev chain is at block #3 and the charge is on it
```

`chain/node/tests/smoke.rs` is that path as a test, so `cargo test -p meshline-chain-node` runs it
when `MESHLINE_RPC_URL` is set and skips it (without failing) when it is not. `MESHLINE_SMOKE_TIMEOUT`
bounds the wait for the first block; CI runs the script under `timeout 600`.

The same thing by hand is four RPC calls (`chain_getHeader`, `state_getRuntimeVersion`,
`author_submitExtrinsic`, `state_getStorage` on `System::Events`); the script exists so nobody has to
assemble the signed payload by hand.

## Weights

`pallets/ledger/src/weights.rs` holds one bound per ledger extrinsic. Three of the five are
**measured**; two are still hand-counted and say so in the file.

| extrinsic | source | ref time | reads / writes | proof |
| --- | --- | --- | --- | --- |
| `send_message` | measured + counted allowance | 122.06 µs | 11 / 3 (+2 / +4) | 8 799 B (+700 B) |
| `record_storage_write` | measured + counted allowance | 77.56 µs | 10 / 2 (+2 / +4) | 6 196 B (+700 B) |
| `expire_quota` | measured | 16.16 µs | 2 / 1 | 3 553 B |
| `register_tombstone` | hand-counted | — | 2 / 2 | 4 KiB bound |
| `refund_escrow` | hand-counted | — | 1 / 1 + transfer | 2 KiB bound |

A measured weight is the analysed execution time plus the proof size the CLI **calculated** for the
benchmark's storage accesses, plus the database cost of those accesses — the shape a generated FRAME
weight file has. The calculated size is the bound and the recorded one is not: the CLI reports both,
and only the calculated figure rounds every accessed item up to its maximum encoded length (8 799 B
against 745 B recorded for `send_message`).

### The quota branch is counted, not measured

`send_message` and `record_storage_write` have two fee paths: the payer's balance, and an activation
quota. The benchmark reaches only the first. It grants a quota and funds the pool, and the charge
does call the treasury for headroom — but `T::QuotaBudget::quota_headroom()` is
`ReleasedThisWindow * quota_pool_bp / 10_000 - QuotaRedeemedThisWindow`, and the treasury releases
nothing before its first monthly window, so headroom is zero at genesis and `spend_quota` pays
nothing. The benchmark's own storage list shows it: `Ledger::Quotas` appears as a read with no write.

The branch cannot be seeded from here either: the treasury depends on this pallet, so the ledger
benchmark has no way to reach `ReleasedThisWindow` without a dependency cycle. So `weights.rs`
carries `quota_covered_allowance()` — two reads and four writes, counted item by item from
`quota::spend_quota` (the pool balance read and the pool account write, the `Quotas` write, the
treasury counter write, and the read and write of `Ledger::QuotaRedeemed`) plus 700 B of proof. It is
an allowance, and it is labelled as one.

**What would make it measured:** the treasury needs to expose a benchmark-only way to seed its
release window — a `#[cfg(feature = "runtime-benchmarks")]` hook on the `QuotaBudget` trait, or a
`BenchmarkHelper`. Then the benchmark's setup sets headroom and the charge takes the quota path for
real, and this section, the allowance and the caveat all go away.

### Regenerating

```sh
cd chain
scripts/benchmark.sh                                # every benchmarked ledger extrinsic
scripts/benchmark.sh pallet_meshline_ledger send_message
STEPS=100 REPEAT=50 scripts/benchmark.sh            # a longer run
OUTPUT=/tmp/w.rs scripts/benchmark.sh               # also write the generated weight file
```

The measurement tool's build needs libclang (`apt install libclang-dev`, or point `LIBCLANG_PATH` at
the directory holding `libclang.so`): one of `frame-benchmarking-cli`'s transitive dependencies runs
bindgen.

The script prints a `Time ~= …`, `Reads`, `Writes` and `Recorded proof Size` block per extrinsic.
Two of those four are not what goes into `pallets/ledger/src/weights.rs`: the time and the read and
write counts are, but the proof component is the CLI's calculated worst case, which the script's
output does not show. Add `--output <path>` to the measurement command to get it — the generated file
prints `Measured`/`Estimated` per extrinsic, and `Estimated` is the number for `weights.rs`. The
generated file itself is not used in place: it has the `WeightInfo<T>` shape, and this pallet's call
sites use plain functions.

Two things about the tool are deliberate:

- **It lives in `chain/bench/`, a workspace of its own.** `frame-benchmarking-cli` pulls the whole
  polkadot/cumulus runtime stack, and two of those crates (`staging-xcm-builder`, `pallet-staking`)
  do not compile when the runtime's `runtime-benchmarks` features are in the same feature
  resolution — they are missing trait items that `frame-support` and `sp-staking` add under it.
  A separate lockfile and feature graph avoids that, and nothing in `chain/node` depends on the
  measurement tool.
- **The measurement reads the runtime blob from a file** (`--runtime …/meshline_chain_runtime.wasm`)
  and builds its state from the runtime's `development` genesis preset, so the measured state
  carries the ratified parameters and the premine. The genesis preset exists for exactly this: the
  node's dev chain spec builds its own genesis in Rust.

Neither `register_tombstone` nor `refund_escrow` has a benchmark definition yet. Their weights stay
hand-counted — errors, writes and a balance transfer counted per access — until they get one.

## Licensing

Two different questions live here, and neither one is settled by looking at a dependency.

**What the dependencies declare.** Verified in `cargo metadata` against this lockfile:

- The registry crates this graph pulls — `sp-*`, `frame-*` and `pallet-*` — declare `Apache-2.0`.
  That is about the crates.io dependencies; this repository's own three pallets
  (`pallet-meshline-ledger`, `pallet-contribution`, `pallet-foundation-treasury`) are path members
  with no `license` field, and are covered by the paragraph below, not by this one.
- Most of the node's client dependencies declare `GPL-3.0-or-later WITH Classpath-exception-2.0`
  and offer no Apache-2.0 alternative: of the 43 `sc-*` crates in this graph, **40 declare that
  expression only** — `sc-service` 0.64, `sc-network` 0.62 and `sc-consensus-grandpa` 0.47 among them
  — and **3 declare `Apache-2.0`** (`sc-allocator` 40, `sc-tracing-proc-macro` 11.1, `sc-utils` 24).
  The mix is why `chain/deny.toml` allows the expression rather than the `sc-*` prefix being one
  licence: those 40 cannot be admitted any other way.

The lockfile supplies the crate list; the licence strings come from each crate's registry metadata,
which `cargo metadata` folds in. Re-checking both is one command:

```sh
cargo metadata --format-version 1 \
  | jq -r '.packages[] | select(.source != null)
           | select(.name|startswith("sc-") or startswith("sp-") or startswith("frame-")
                    or startswith("pallet-"))
           | "\(.name) \(.version) \(.license)"' | sort
```

Path members are filtered out by `select(.source != null)` — the same filter that keeps this
repository's own unlicensed pallets out of the dependency counts.

**What this repository declares about its own code: nothing.** There is no `LICENSE` file and no
`license` field in any manifest, at the root or in `chain/`. So the terms of `chain/node`,
`chain/runtime`, the pallets and everything else are undecided — and a dependency's licence does not
decide them, because a crate published under Apache-2.0 may be used in a work distributed under other
terms. Choosing and adding a `LICENSE` plus manifest `license` fields is the project owner's call.

**What follows from the node linking the `sc-*` crates** is a licence-review question, and this file
does not answer it. The Classpath exception's text grants permission "to link this library with
independent modules to produce an executable, regardless of the license terms of these independent
modules", and it names static as well as dynamic linking — so it is not a Java-only clause and it does
bear on a Rust binary. It is also conditional, and which GPL obligations survive for the linked library
is exactly what a reviewer has to read. `cargo deny` can hold the line on which licence expressions are
permitted; it cannot decide distribution terms, and nothing here should be quoted as if it had.

## Deviations, and what is still owed

Two points where the code cannot follow ADR-0002 §4 rule 2 literally:

1. **The cap is applied per claim, not at epoch close.** Closing an epoch would need an unbounded
   iteration over payers inside one block, so `cap_single_source` checks each payout against the
   relay's running epoch total. The withheld part stays on the receipt's claim record and in the
   escrow, so it is claimable later rather than lost.
2. **`EconomyConfig::relay_cap_floor` exempts small relays.** Read strictly, "one payer may fund at
   most 20% of a relay's income" means a relay with a single customer must earn exactly nothing, and
   its carry can never clear, because the relay's income only grows when someone is paid. Below
   `relay_cap_floor` (1,000 Coin per epoch) the rule is therefore not applied; above it the bound is
   the one the ADR states, on the post-payment total: `payer_so_far + p <= share * (relay_total + p)`.
   **Ratified** by the Captain on 2026-12-01 and recorded in ADR-0002 §4 rule 2 as amended by
   `47cde9c`; the constant is the single place to adjust.

### The activation fee quota (ADR-0002 §4 rule 4)

A new identity locks `bond_activation` for `activation_lock_secs` (90 days, longer than the 14-day
unbond cooldown) and receives `activation_quota` (0.5 Coin) as a **quota**, not as coins:

- It is recorded against the identity in `pallet-meshline-ledger::Quotas`, never added to its balance,
  so there is no extrinsic that can move it to anyone else.
- It may pay only that identity's own message fee and storage rent (`spend_quota` is called from
  `charge_message` and `charge_storage` with the payer, and no other call site exists). The Coin goes
  from the treasury's quota pool (`QuotaPool`) straight to the fee sink or the rent escrow, so the
  operator is paid and the identity never sees a transferable balance.
- It lapses after `quota_validity_secs` (90 days). A lapsed quota is not consulted and its unspent
  remainder simply ceases to exist; `expire_quota` lets anyone drop the dead row.
- The pool's *redemptions* are capped per 30-day window at `quota_pool_bp` (0.5%) of what the treasury
  released in that window — `QuotaBudget`, implemented by the treasury pallet — so quota spending
  stays inside the release curve rather than beside it. Funding the pool is an ordinary approved
  treasury spend.

### The reward-pool emission curve (ADR-0003 §2)

`primitives::emission` holds the curve as an integer table: tier `i` pays `floor(pool * 0.5^i / 2922)`
per epoch, 1461 epochs per tier, and the tail drains the remainder at the last tier's rate. The
contribution pallet pays one epoch at epoch close, on its own counter, so a quiet chain cannot skip a
tier. Each epoch: 15% to the validator slice, then the 85% operator pot weighted by
`min(capacity_i, 4 * median)` with a 2% per-operator ceiling, and the unallocated remainder carried for
at most four epochs before it folds into the next tier. Eligibility is the ADR's four gates — a bond of
at least `min_bond` (100 Coin), `min_service_days` (30) in service, a `min_pass_bp` (99%) pass rate over
`pass_lookback_epochs` (30), and no revocation. Every number is in `EmissionConfig`.

The per-epoch income ceiling is the **smaller** of `operator_cap_bp` (2%) of the operator pot and
`bond_yield_cap_bp` (50%) of the operator's own bond, so reward capture costs capital rather than
traffic: to earn N Coin an epoch an operator must have roughly 2N locked, and the 14-day unbond cooldown
keeps that capital from rotating. Raising the share pays operators faster and makes the pool farmable
with a small bond; lowering it slows bootstrap and rewards only the deeply bonded.
**已由 Captain 拍板 2026-12-01** (option 1: a capital-proportional ceiling rather than a higher
`min_bond`), and reported to raiot for an ADR-0003 amendment rather than edited into the ADR here.

Two seams, deliberately left open and named here so nobody assumes they are closed:

1. **The validator slice lands in `ValidatorPool`, not on the block author.** The runtime has no
   `pallet_authorship`, so there is no author to name; `sc-basic-authorship` in the node builds blocks
   without creating one. When authorship lands, the payout target changes from that account to the
   author and nothing else in the curve moves.
2. **"At most three operator identities per staking address" is not modelled.** The chain has no
   staking-address mapping to count identities against, so there is nothing to check. The rule becomes
   enforceable when such a mapping exists; until then this is a known gap rather than a constraint.

### Still owed: nothing further from this thread

The activation quota and the emission curve were the two mechanisms ADR-0002 §4 rule 4 and ADR-0003 §2
specify and the chain did not implement. Both are in.
