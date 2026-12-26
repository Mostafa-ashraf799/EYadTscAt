#!/usr/bin/env bash
# Workers must survive the relay being away: started before it, and restarted.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd ../eyabt && cargo build --release -p eyabt-cli)
(cd net && cargo build --release)
N="$PWD/net/target/release/eyad-net"
C="$PWD/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7012}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$DIR"' EXIT
cd "$DIR"
BRIDGE=$("$C" id --identity-file bridge.key 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
relay() { "$C" relay --enable --identity-file bridge.key --local-listen "127.0.0.1:$PORT" >>relay.log 2>&1 & RELAY=$!; }
job() {
  timeout 120 "$N" primes 2000000 --key co.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" \
    --worker "$W1" --worker "$W2" | grep -q 'primes below 2000000: 148933'
}
CO=$("$N" id --key co.key); W1=$("$N" id --key w1.key); W2=$("$N" id --key w2.key)
for w in w1 w2; do
  "$N" worker --key $w.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" --coordinator "$CO" >$w.log 2>&1 </dev/null &
done
sleep 3; relay; sleep 17
job; echo "workers started before the relay: ok"
kill $RELAY; sleep 3; relay; sleep 20
job; echo "relay restarted: ok"
# Now pull the relay away in the middle of a job.
"$N" primes 100000000 --key co.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" \
  --worker "$W1" --worker "$W2" >mid.out 2>mid.log &
JOB=$!
for _ in $(seq 600); do tr '\r' '\n' <mid.log | grep -qE '^([5-9]|1[0-9])/40' && break; sleep 0.1; done
kill $RELAY; sleep 4; relay
wait $JOB
grep -q 'connection lost' mid.log || { echo "the job ended before the relay was stopped"; exit 1; }
grep -q 'primes below 100000000: 5761455' mid.out; echo "relay restarted during a job: ok"
grep -h 'connection lost\|connected again' w1.log
echo PASS
