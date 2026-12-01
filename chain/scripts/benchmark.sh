#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Regenerate the ledger's weights with frame-benchmarking.
#
# Two workspaces, because `frame-benchmarking-cli` cannot share a feature resolution with the
# runtime's own `runtime-benchmarks` features in this train: two of the CLI's transitive runtime
# crates (`staging-xcm-builder`, `pallet-staking`) then fail on trait items that `frame-support` and
# `sp-staking` only grow under that feature. So the measurement tool lives in `bench/`, with its own
# lockfile, and reads the runtime's benchmark-enabled blob from a file.
#
# Usage:
#   scripts/benchmark.sh                                    # every ledger benchmark
#   scripts/benchmark.sh pallet_meshline_ledger send_message
#   STEPS=100 REPEAT=50 scripts/benchmark.sh                # a longer run
#   OUTPUT=/tmp/w.rs scripts/benchmark.sh                   # also write the generated weight file
#
# The generated file is where the calculated proof size comes from: its `Estimated` line is the bound
# `weights.rs` uses, and the script's own `Recorded proof Size` output is not.
set -euo pipefail

cd "$(dirname "$0")/.."

PALLET=${1:-pallet_meshline_ledger}
EXTRINSIC=${2:-*}
STEPS=${STEPS:-50}
REPEAT=${REPEAT:-20}
BLOB=target/release/wbuild/meshline-chain-runtime/meshline_chain_runtime.wasm
OUTPUT_ARGS=()
if [ -n "${OUTPUT:-}" ]; then OUTPUT_ARGS=(--output "$OUTPUT"); fi

echo "benchmark: building the runtime with runtime-benchmarks"
cargo build --release -p meshline-chain-runtime --features runtime-benchmarks

echo "benchmark: building the measurement tool"
(cd bench && SKIP_WASM_BUILD=1 cargo build --release)

echo "benchmark: measuring $PALLET / $EXTRINSIC (steps $STEPS, repeat $REPEAT)"
bench/target/release/meshline-chain-bench pallet \
    --runtime "$BLOB" \
    --genesis-builder runtime \
    --pallet "$PALLET" \
    --extrinsic "$EXTRINSIC" \
    --steps "$STEPS" \
    --repeat "$REPEAT" \
    ${OUTPUT_ARGS[@]+"${OUTPUT_ARGS[@]}"}
