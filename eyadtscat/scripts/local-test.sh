#!/usr/bin/env bash
# Builds everything and runs one job over EYabT on this machine:
# a relay, two workers and a coordinator. Needs Rust and ../eyabt.
set -euo pipefail
cd "$(dirname "$0")/.."
[ -d ../eyabt ] || { echo "put the eyabt folder next to eyadtscat"; exit 1; }
(cd ../eyabt && cargo build --release -p eyabt-cli)
(cd net && cargo build --release)
N="$PWD/net/target/release/eyad-net"
C="$PWD/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7011}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$DIR"' EXIT
cd "$DIR"
BRIDGE=$("$C" id --identity-file bridge.key 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
"$C" relay --enable --identity-file bridge.key --local-listen "127.0.0.1:$PORT" >relay.log 2>&1 &
sleep 1
CO=$("$N" id --key co.key); W1=$("$N" id --key w1.key); W2=$("$N" id --key w2.key)
for w in w1 w2; do
  "$N" worker --key $w.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" --coordinator "$CO" >$w.log 2>&1 </dev/null &
done
sleep 1
OUT=$("$N" primes 5000000 --key co.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" \
  --worker "$W1" --worker "$W2" --ledger ledger.csv)
echo "$OUT"
"$N" report ledger.csv
echo "$OUT" | grep -q 'primes below 5000000: 348513' && echo "PASS"
