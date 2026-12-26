#!/usr/bin/env bash
# One job on two real devices on the same home/office network.
#   device A:  ./scripts/two-devices.sh host
#   device B:  ./scripts/two-devices.sh join <A-ip> <bridge-id> <coordinator-id>
#   device A (second terminal):  ./scripts/two-devices.sh run <B-worker-id>
# For AI jobs: start sk_serve on both, set ENGINE=127.0.0.1:8080 for host and join,
# then: ./scripts/two-devices.sh run <B-worker-id> prompts.txt
# Keep the port inside your own network; do not open it on your router.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
[ -d ../eyabt ] || { echo "put the eyabt folder next to eyadtscat"; exit 1; }
N="$ROOT/net/target/release/eyad-net"
C="$ROOT/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7011}"
DIR="${EYAD_HOME:-$HOME/.eyadtscat}"

build() {
  (cd ../eyabt && cargo build --release -p eyabt-cli)
  (cd net && cargo build --release)
  mkdir -p "$DIR"; chmod 700 "$DIR"
}
bridge_id() { "$C" id --identity-file "$DIR/bridge.key" 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1; }

case "${1:-}" in
  host)
    build
    BRIDGE=$(bridge_id); CO=$("$N" id --key "$DIR/co.key"); W=$("$N" id --key "$DIR/worker.key")
    "$C" relay --enable --identity-file "$DIR/bridge.key" --local-listen "0.0.0.0:$PORT" >"$DIR/relay.log" 2>&1 &
    RELAY=$!
    trap 'kill $RELAY 2>/dev/null || true' EXIT
    sleep 1
    kill -0 $RELAY 2>/dev/null || { cat "$DIR/relay.log"; exit 1; }
    IP=$( (hostname -I 2>/dev/null || ipconfig getifaddr en0 2>/dev/null) | awk '{print $1}' || true)
    echo
    echo "On the second device run:"
    echo "  ./scripts/two-devices.sh join ${IP:-<this-device-ip>} $BRIDGE $CO"
    echo
    echo "This device is also a worker. Ctrl+C stops both."
    "$N" worker --key "$DIR/worker.key" --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" --coordinator "$CO" ${ENGINE:+--engine "$ENGINE"} </dev/null
    ;;
  join)
    [ $# -eq 4 ] || { echo "usage: $0 join <ip> <bridge-id> <coordinator-id>"; exit 2; }
    build
    W=$("$N" id --key "$DIR/worker.key")
    echo
    echo "On the first device (second terminal) run:"
    echo "  ./scripts/two-devices.sh run $W"
    echo
    echo "Type pause, resume or quit here to control this device."
    exec "$N" worker --key "$DIR/worker.key" --connect "$2:$PORT" --bridge "$3" --coordinator "$4" ${ENGINE:+--engine "$ENGINE"}
    ;;
  run)
    [ $# -eq 2 ] || [ $# -eq 3 ] || { echo "usage: $0 run <second-device-worker-id> [prompts.txt]"; exit 2; }
    BRIDGE=$(bridge_id); W=$("$N" id --key "$DIR/worker.key")
    if [ $# -eq 3 ]; then
      case "$3" in /*) FILE="$3" ;; *) FILE="$ROOT/$3" ;; esac
      JOB=(ai "$FILE")
    else
      JOB=(primes 20000000)
    fi
    "$N" "${JOB[@]}" --key "$DIR/co.key" --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" \
      --worker "$W" --worker "$2" --ledger "$DIR/ledger.csv"
    "$N" report "$DIR/ledger.csv"
    [ $# -eq 3 ] || echo "expected: primes below 20000000 = 1270607"
    ;;
  *)
    sed -n '2,8p' "$0"; exit 2 ;;
esac
