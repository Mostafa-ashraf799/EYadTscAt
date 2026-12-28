#!/usr/bin/env bash
# A real AI job: two Sakmt engines, two workers, one coordinator, all here.
#   ./scripts/ai-test.sh /path/to/model.gguf
# The model must be one that Sakmt core can load. SAKMT_DIR overrides ../sakmt.
# PROMPTS=file (one prompt per line) and MAXTOKENS=n override the defaults.
set -euo pipefail
[ $# -ge 1 ] && [ -f "$1" ] || { echo "usage: $0 model.gguf [extra sk_serve options]"; exit 2; }
MODEL="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"; shift
[ -z "${PROMPTS:-}" ] || PROMPTS="$(cd "$(dirname "$PROMPTS")" && pwd)/$(basename "$PROMPTS")"
cd "$(dirname "$0")/.."
SAKMT="${SAKMT_DIR:-$PWD/../sakmt}"
[ -f "$SAKMT/sakmt.mk" ] || { echo "Sakmt core not found at $SAKMT"; exit 1; }
MAKE=make; command -v gmake >/dev/null && MAKE=gmake
(cd "$SAKMT" && $MAKE -s -f sakmt.mk tools/sk_serve >/dev/null)
(cd ../eyabt && cargo build --release -p eyabt-cli)
(cd net && cargo build --release)
N="$PWD/net/target/release/eyad-net"
C="$PWD/../eyabt/target/release/eyabt-cli"
PORT="${PORT:-7013}"
DIR="$(mktemp -d)"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$DIR"' EXIT
cd "$DIR"
export SAKMT_API_KEY="local-$RANDOM$RANDOM$RANDOM"
BRIDGE=$("$C" id --identity-file bridge.key 2>/dev/null | grep -oE '[0-9a-f]{64}' | head -1)
"$C" relay --enable --identity-file bridge.key --local-listen "127.0.0.1:$PORT" >relay.log 2>&1 &
CO=$("$N" id --key co.key); IDS=()
for n in 1 2; do
  "$SAKMT/tools/sk_serve" "$MODEL" --port $((PORT + n)) "$@" >engine$n.log 2>&1 &
  ENGINE_PID=$!
  for _ in $(seq 600); do
    grep -q 'listening on' engine$n.log && break
    kill -0 $ENGINE_PID 2>/dev/null || { cat engine$n.log; exit 1; }
    sleep 0.2
  done
  IDS+=("$("$N" id --key w$n.key)")
  "$N" worker --key w$n.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" --coordinator "$CO" \
    --engine 127.0.0.1:$((PORT + n)) >w$n.log 2>&1 </dev/null &
done
if [ -n "${PROMPTS:-}" ]; then cp "$PROMPTS" prompts.txt; else printf 'hello\nمرحبا، عرف نفسك\n' >prompts.txt; fi
"$N" ai prompts.txt --key co.key --connect "127.0.0.1:$PORT" --bridge "$BRIDGE" \
  --worker "${IDS[0]}" --worker "${IDS[1]}" --max-tokens "${MAXTOKENS:-32}" --ledger ledger.csv
"$N" report ledger.csv
echo PASS
