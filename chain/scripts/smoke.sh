#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# One-command smoke path for the chain node.
#
# Starts a dev node on a free port, waits until it produces blocks, submits one escrow charge
# (`Ledger::send_message`) signed by Alice, and prints the block that carried it and the event it
# emitted. CI runs this script under a wall-clock timeout, so a hung node fails the job instead of
# holding the queue.
#
# Environment:
#   MESHLINE_NODE_BIN      node binary (default target/debug/meshline-chain-node)
#   MESHLINE_SMOKE_PORT    RPC port (default: a random port in 20000-39999)
#   MESHLINE_SMOKE_TIMEOUT seconds to wait for the first block (default 180)
#   MESHLINE_SMOKE_LOG     where the node's log goes (default: a temp file, kept on failure)
set -euo pipefail

cd "$(dirname "$0")/.."

BIN=${MESHLINE_NODE_BIN:-target/debug/meshline-chain-node}
PORT=${MESHLINE_SMOKE_PORT:-$((20000 + RANDOM % 20000))}
DEADLINE=${MESHLINE_SMOKE_TIMEOUT:-180}
LOG=${MESHLINE_SMOKE_LOG:-$(mktemp -t meshline-smoke-node.XXXXXX.log)}

rpc() {
    curl -s -H 'Content-Type: application/json' \
        -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"$1\",\"params\":[]}" \
        "http://127.0.0.1:$PORT"
}

# The best block number as a decimal integer, or 0 while the RPC is not up yet.
height() {
    rpc chain_getHeader |
        python3 -c 'import json,sys; print(int(json.load(sys.stdin)["result"]["number"],16))' 2>/dev/null ||
        echo 0
}

if [ ! -x "$BIN" ]; then
    echo "smoke: $BIN is missing, building it" >&2
    cargo build -p meshline-chain-node
fi

NODE_PID=""
cleanup() {
    if [ -n "$NODE_PID" ] && kill -0 "$NODE_PID" 2>/dev/null; then
        kill "$NODE_PID" 2>/dev/null || true
        wait "$NODE_PID" 2>/dev/null || true
    fi
}
trap cleanup EXIT

echo "smoke: starting the node on rpc port $PORT (log: $LOG)"
"$BIN" --dev --tmp --alice --rpc-port "$PORT" >"$LOG" 2>&1 &
NODE_PID=$!

for _ in $(seq 1 "$DEADLINE"); do
    if ! kill -0 "$NODE_PID" 2>/dev/null; then
        echo "smoke: the node exited before producing a block" >&2
        tail -40 "$LOG" >&2
        exit 1
    fi
    if [ "$(height)" -ge 1 ]; then
        break
    fi
    sleep 1
done
if [ "$(height)" -lt 1 ]; then
    echo "smoke: no block within ${DEADLINE}s" >&2
    tail -40 "$LOG" >&2
    exit 1
fi
echo "smoke: node is producing blocks (at #$(height))"

MESHLINE_RPC_URL="ws://127.0.0.1:$PORT" \
    cargo test -p meshline-chain-node --test smoke -- --nocapture

echo "smoke: ok — the dev chain is at block #$(height) and the charge is on it"
