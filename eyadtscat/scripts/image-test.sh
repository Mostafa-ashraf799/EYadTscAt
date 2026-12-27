#!/usr/bin/env bash
# An image job over the network: two workers, two image servers, all here.
# Uses colibri's stub engine, so it needs no model. SAKMT_DIR overrides ../sakmt.
set -euo pipefail
cd "$(dirname "$0")/.."
HERE="$PWD"
SAKMT="${SAKMT_DIR:-$PWD/../sakmt}"
ENGINES="$SAKMT/engines/colibri/c"
[ -f "$ENGINES/tools/qwenimage_stub.py" ] || { echo "colibri engine not found at $ENGINES"; exit 1; }
(cd ../eyabt && cargo build --release -p eyabt-cli)
(cd net && cargo build --release)
N="$PWD/net/target/release/eyad-net"
C="$PWD/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7023}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$DIR"' EXIT
cd "$DIR"
unset SAKMT_API_KEY COLI_API_KEY
BRIDGE=$("$C" id --identity-file bridge.key 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
"$C" relay --enable --identity-file bridge.key --local-listen "127.0.0.1:$PORT" >relay.log 2>&1 &
CO=$("$N" id --key co.key); IDS=()
for n in 1 2; do
  PYTHONDONTWRITEBYTECODE=1 python3 "$HERE/scripts/image_stub_server.py" "$ENGINES" $((PORT + n)) >engine$n.log 2>&1 &
  ENGINE_PID=$!
  for _ in $(seq 100); do
    grep -q 'listening on' engine$n.log && break
    kill -0 $ENGINE_PID 2>/dev/null || { cat engine$n.log; exit 1; }
    sleep 0.2
  done
  IDS+=("$("$N" id --key w$n.key)")
  "$N" worker --key w$n.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" --coordinator "$CO" \
    --engine 127.0.0.1:$((PORT + n)) --allow image >w$n.log 2>&1 </dev/null &
done
printf 'a red fox in the snow\nقطة على سطح البيت\n' >prompts.txt
"$N" image prompts.txt out --key co.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" \
  --worker "${IDS[0]}" --worker "${IDS[1]}" --size 512x384 --ledger ledger.csv
[ "$(head -c 4 out/1.png | tail -c 3)" = PNG ] && [ -s out/2.png ] && ! cmp -s out/1.png out/2.png
"$N" report ledger.csv
echo PASS
