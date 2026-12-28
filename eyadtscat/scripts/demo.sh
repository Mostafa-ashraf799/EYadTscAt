#!/usr/bin/env bash
# A whole rental network on this machine, with the live dashboard.
# Open the printed address in a browser. Ctrl-C stops everything.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd ../eyabt && cargo build --release -p eyabt-cli)
(cd net && cargo build --release)
N="$PWD/net/target/release/eyad-net"
C="$PWD/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7053}"
WEB="${WEB:-8088}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$DIR"' EXIT
trap 'exit 0' INT TERM
cd "$DIR"
BRIDGE=$("$C" id --identity-file bridge.key 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
"$C" relay --enable --identity-file bridge.key --local-listen "127.0.0.1:$PORT" >relay.log 2>&1 &
NET=(--connect "127.0.0.1:$PORT" --bridge "$BRIDGE")
HUB=$("$N" id --key hub.key); ME=$("$N" id --key renter.key)
"$N" operator book.csv --credit "$ME" --amount 100000 >/dev/null
for n in 1 2 3 4 5; do
  "$N" operator book.csv --approve "$("$N" id --key w$n.key)" >/dev/null
done
"$N" hub --book book.csv --key hub.key "${NET[@]}" --dashboard "127.0.0.1:$WEB" >hub.log 2>&1 &
HUB_PID=$!
sleep 1
kill -0 $HUB_PID 2>/dev/null || { cat hub.log; exit 1; }
# Five devices at different speeds and prices, slowed so the work can be seen.
CPU=(4 6 3 5 4); PRICE=(0.002 0.002 0.001 0.003 0.002)
for n in 1 2 3 4 5; do
  "$N" worker --key w$n.key "${NET[@]}" --coordinator "$HUB" --announce \
    --cpu "${CPU[$((n - 1))]}" --rent "${PRICE[$((n - 1))]}" >w$n.log 2>&1 </dev/null &
done
sleep 2
echo
echo "  dashboard: http://127.0.0.1:$WEB/    (Ctrl-C to stop)"
echo
round=0
while true; do
  round=$((round + 1))
  "$N" render "picture$round.bmp" --key renter.key "${NET[@]}" --hub "$HUB" >job.log 2>&1 || tail -2 job.log
  rm -f "picture$round.bmp"
  sleep 4
  # A different job each time, so it is computed again and not just returned.
  "$N" primes $((3000000 + round * 1000)) --key renter.key "${NET[@]}" --hub "$HUB" >job.log 2>&1 || tail -2 job.log
  sleep 4
done
