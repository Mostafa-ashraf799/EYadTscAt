#!/usr/bin/env bash
# Renting devices: three owners with different prices, one renter, all here.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd ../eyabt && cargo build --release -p eyabt-cli)
(cd net && cargo build --release)
N="$PWD/net/target/release/eyad-net"
C="$PWD/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7033}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$DIR"' EXIT
cd "$DIR"
BRIDGE=$("$C" id --identity-file bridge.key 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
"$C" relay --enable --identity-file bridge.key --local-listen "127.0.0.1:$PORT" >relay.log 2>&1 &
CO=$("$N" id --key co.key); W=(); PRICE=(0.002 0.003 0.500)
for n in 0 1 2; do
  W+=(--worker "$("$N" id --key w$n.key)")
  "$N" worker --key w$n.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" --coordinator "$CO" \
    --rent "${PRICE[$n]}" --for-hours 1 >w$n.log 2>&1 </dev/null &
done
sleep 1
NET=(--key co.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE")
"$N" market "${NET[@]}" "${W[@]}"
"$N" wallet wallet.csv --add 10
if "$N" primes 2000000 "${NET[@]}" "${W[@]}" --wallet wallet.csv --budget 0.1 2>poor.log; then
  echo "FAIL: ran without enough credit"; exit 1
fi
cat poor.log
# The dear device does not fit this budget, so only the two cheap ones are used.
"$N" primes 2000000 "${NET[@]}" "${W[@]}" --wallet wallet.csv --budget 2
"$N" wallet wallet.csv | tee after.txt
# 200 units, paid to both: 200 * (0.002 + 0.003) = 1 TER.
grep -q 'balance 9.000 TER' after.txt
[ "$(grep -c '^owed to' after.txt)" = 2 ]
echo PASS
