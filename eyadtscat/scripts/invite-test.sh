#!/usr/bin/env bash
# The short way, exactly as three people would use it: an operator, two device
# owners and a renter, each with their own home folder. Runs on Linux, macOS and
# Git Bash on Windows. BIN=folder with eyad-net and eyabt-cli skips building.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -z "${BIN:-}" ]; then
  (cd ../eyabt && cargo build --release -p eyabt-cli)
  (cd net && cargo build --release)
  BIN="$(mktemp -d)"
  cp net/target/release/eyad-net ../eyabt/target/release/eyabt-cli "$BIN/"
fi
N="$(cd "$BIN" && pwd)/eyad-net"
PORT="${PORT:-7063}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; sleep 1; rm -rf "$DIR" 2>/dev/null || true' EXIT
cd "$DIR"
# Programs on Windows need Windows paths.
here() { if command -v cygpath >/dev/null; then cygpath -m "$DIR/$1"; else echo "$DIR/$1"; fi; }
as() { local who="$1"; shift; EYAD_HOME="$(here "$who")" "$N" "$@"; }

EYAD_HOME="$(here operator)" "$N" server --address "127.0.0.1:$PORT" --dashboard 127.0.0.1:0 >server.log 2>&1 &
for _ in $(seq 100); do grep -q '^hub ready' server.log && break; sleep 0.2; done
CODE=$(grep -o 'EYAD1-[^ ]*' server.log | tr -d '\r')
BOOK="$(here operator)/server/book.csv"
for who in ali sara; do
  EYAD_HOME="$(here $who)" "$N" join "$CODE" --rent 0.002 >$who.log 2>&1 </dev/null &
  for _ in $(seq 100); do grep -qE '^ +[0-9a-f]{64}' $who.log && break; sleep 0.2; done
  "$N" operator "$BOOK" --approve "$(grep -oE '[0-9a-f]{64}' $who.log | head -1)" >/dev/null
done
# The renter learns their account ID from the first command, then gets credit.
ME=$(as renter balance --code "$CODE" 2>&1 >/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
"$N" operator "$BOOK" --credit "$ME" --amount 10 >/dev/null
# Devices announce every few seconds: wait until both have been heard.
sleep 12
as renter primes 2000000 --code "$CODE" | tee answer.txt
grep -q 'primes below 2000000: 148933' answer.txt
as renter balance --code "$CODE" | grep -q 'balance 9.200 TER'
echo PASS
