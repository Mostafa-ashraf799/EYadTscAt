#!/usr/bin/env bash
# One big model split over YOUR OWN devices with the colibri engine (GLM,
# GLM-5.3 and DeepSeek V4.1 families). Every device needs the same model folder.
# Traffic between devices goes through an encrypted EYabT tunnel that only the
# two named devices can use.
#
#   1. main device:    ./scripts/split-model.sh id
#   2. helper devices: ./scripts/split-model.sh help-with MODEL_DIR MAIN_ID [port]
#   3. main device:    ./scripts/split-model.sh serve MODEL_DIR IP:PORT:HELPER_ID ...
# Then point an EYadTscAt worker on the main device at --engine 127.0.0.1:8000.
#
# The helpers still see parts of what the model computes, so they must be
# devices you trust.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
usage() { sed -n '2,13p' "$0"; exit 2; }
DIR="${EYAD_HOME:-$HOME/.eyadtscat}"
N="$ROOT/net/target/release/eyad-net"
(cd "$ROOT/net" && cargo build --release -q)
mkdir -p "$DIR"; chmod 700 "$DIR"

if [ "${1:-}" = id ]; then exec "$N" id --key "$DIR/tunnel.key"; fi
[ $# -ge 3 ] || usage
MODE="$1"; MODEL="$(cd "$2" && pwd)"; shift 2
ENGINES="${SAKMT_DIR:-$ROOT/../sakmt}/engines/colibri"
[ -f "$ENGINES/c/coli" ] || { echo "colibri not found at $ENGINES (run ./get-engines.sh)"; exit 1; }
TARGET=colibri
grep -q 'glm5_3\|glm53' "$MODEL/config.json" && TARGET=glm53
grep -q 'deepseek_v4' "$MODEL/config.json" && TARGET=deepseek_v41
# Without this the helper would accept unencrypted connections from the network.
if ! grep -q 'EYadTscAt: CLUSTER_WORKER_BIND' "$ENGINES/c/colibri.c"; then
  patch -s -d "$ENGINES/c" -p1 < "$ROOT/patches/colibri-cluster-bind.patch"
  rm -f "$ENGINES/c/colibri" "$ENGINES/c/deepseek_v41"
fi
make -s -C "$ENGINES/c" "$TARGET" >/dev/null
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT

case "$MODE" in
  help-with)
    MAIN="$1"; PORT="${2:-9100}"; LOCAL="${LOCAL_PORT:-$((PORT + 1000))}"
    ME=$("$N" id --key "$DIR/tunnel.key")
    echo "add to the serve command on the main device:  <this-device-ip>:$PORT:$ME"
    "$N" tunnel-serve --key "$DIR/tunnel.key" --peer "$MAIN" --listen "0.0.0.0:$PORT" --to "127.0.0.1:$LOCAL" &
    CLUSTER_WORKER_BIND=127.0.0.1 python3 "$ENGINES/c/coli" cluster worker --model "$MODEL" \
      --advertise-host 127.0.0.1 --port "$LOCAL"
    ;;
  serve)
    : "${COLI_API_KEY:?set COLI_API_KEY to any secret first}"
    WORKERS=""; LOCAL="${TUNNEL_BASE:-9200}"
    for helper in "$@"; do
      IFS=: read -r ip port id <<<"$helper"
      [ -n "${id:-}" ] || usage
      "$N" tunnel-open --key "$DIR/tunnel.key" --peer "$id" --connect "$ip:$port" --listen "127.0.0.1:$LOCAL" &
      WORKERS="${WORKERS:+$WORKERS,}127.0.0.1:$LOCAL"; LOCAL=$((LOCAL + 1))
    done
    sleep 1
    python3 "$ENGINES/c/coli" serve --model "$MODEL" --cluster-workers "$WORKERS" \
      --host 127.0.0.1 --port "${API_PORT:-8000}" --ngen "${NGEN:-512}"
    ;;
  *) usage ;;
esac
