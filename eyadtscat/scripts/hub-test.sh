#!/usr/bin/env bash
# The rental hub: owners announce, a renter with credit sends jobs. All here.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd ../eyabt && cargo build --release -p eyabt-cli)
(cd net && cargo build --release)
N="$PWD/net/target/release/eyad-net"
C="$PWD/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7043}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$DIR"' EXIT
cd "$DIR"
BRIDGE=$("$C" id --identity-file bridge.key 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
"$C" relay --enable --identity-file bridge.key --local-listen "127.0.0.1:$PORT" >relay.log 2>&1 &
NET=(--connect "127.0.0.1:$PORT" --bridge "$BRIDGE")
HUB=$("$N" id --key hub.key); ME=$("$N" id --key renter.key); STRANGER=$("$N" id --key stranger.key)
PRICE=(0.002 0.003 0.001)
for n in 0 1 2 3; do
  D[n]=$("$N" id --key w$n.key)
done
# The third device is never approved: it must earn nothing.
"$N" operator book.csv --approve "${D[0]}" >/dev/null
"$N" operator book.csv --approve "${D[1]}" >/dev/null
"$N" operator book.csv --approve "${D[3]}" >/dev/null
"$N" operator book.csv --credit "$ME" --amount 10 >/dev/null
"$N" hub --book book.csv --key hub.key "${NET[@]}" >hub.log 2>&1 &
HUB_PID=$!
sleep 1
for n in 0 1 2; do
  "$N" worker --key w$n.key "${NET[@]}" --coordinator "$HUB" --announce --rent "${PRICE[$n]}" >w$n.log 2>&1 </dev/null &
  W[n]=$!
done
sleep 2
if "$N" primes 2000000 --key stranger.key "${NET[@]}" --hub "$HUB" 2>no.log; then echo "FAIL: ran without credit"; exit 1; fi
cat no.log
"$N" primes 2000000 --key renter.key "${NET[@]}" --hub "$HUB" --budget 2
"$N" balance --key renter.key "${NET[@]}" --hub "$HUB" | tee balance.txt
grep -q 'balance 9.000 TER' balance.txt
# The same job again returns the stored results and costs nothing.
"$N" primes 2000000 --key renter.key "${NET[@]}" --hub "$HUB" --budget 2
"$N" balance --key renter.key "${NET[@]}" --hub "$HUB" | grep -q 'balance 9.000 TER'
# A picture costs more than what is left until the operator adds credit.
if "$N" render picture.bmp --key renter.key "${NET[@]}" --hub "$HUB" 2>no.log; then echo "FAIL: overspent"; exit 1; fi
cat no.log
"$N" operator book.csv --credit "$ME" --amount 5 >/dev/null
"$N" render picture.bmp --key renter.key "${NET[@]}" --hub "$HUB"
[ "$(head -c 2 picture.bmp)" = BM ]
"$N" operator book.csv | tee book.txt
grep -q "device ${D[0]}: owed" book.txt
! grep -q "${D[2]}" book.csv
grep -q 'not approved' w2.log
# Kill the hub in the middle of a job: it must finish it after restarting,
# and the renter must pay exactly once for each task.
"$N" operator book.csv --credit "$ME" --amount 100 >/dev/null
"$N" primes 40000000 --key renter.key "${NET[@]}" --hub "$HUB" >long.txt 2>long.log &
JOB=$!
for _ in $(seq 600); do grep -qE '^[1-9][0-9]*/40' long.log 2>/dev/null && break; sleep 0.05; done
kill -9 $HUB_PID
grep -q '40/40' long.log && { echo "FAIL: the job ended before the hub was killed"; exit 1; }
"$N" hub --book book.csv --key hub.key "${NET[@]}" >hub2.log 2>&1 &
wait $JOB
grep -q 'continuing 1 unfinished job' hub2.log
grep -q 'primes below 40000000: 2433654' long.txt
# 4000 units at 0.005 = 20 TER at most; a crash may only make it cheaper.
grep -E 'this job cost (19\.[0-9]+|20\.000) TER' long.log
# A device switches off mid-job and another one, started late, takes its place.
"$N" primes 30000000 --key renter.key "${NET[@]}" --hub "$HUB" >swap.txt 2>swap.log &
JOB=$!
for _ in $(seq 600); do grep -qE '^[1-9][0-9]*/40' swap.log 2>/dev/null && break; sleep 0.05; done
kill -9 ${W[0]}
grep -q '40/40' swap.log && { echo "FAIL: the job ended before the device was stopped"; exit 1; }
"$N" worker --key w3.key "${NET[@]}" --coordinator "$HUB" --announce --rent 0.002 >w3.log 2>&1 </dev/null &
wait $JOB
grep -q 'primes below 30000000: 1857859' swap.txt
grep -q "${D[3]} joined the running job" hub2.log
grep -q ",${D[3]}," book.csv
echo PASS
