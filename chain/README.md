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
