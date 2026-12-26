#!/usr/bin/env bash
# One big model split over YOUR OWN devices with the colibri engine (GLM,
# GLM-5.3 and DeepSeek V4.1 families). Every device needs the same model folder.
#   helper devices:  ./scripts/split-model.sh help-with MODEL_DIR THIS_DEVICE_IP [port]
#   main device:     ./scripts/split-model.sh serve MODEL_DIR IP:PORT[,IP:PORT...]
# Then point an EYadTscAt worker on the main device at --engine 127.0.0.1:8000.
#
# WARNING: the link between these devices is NOT encrypted or authenticated, and
# on GLM and DeepSeek the helper listens on ALL its network interfaces. Anyone
# who can reach the port can use it. Home network or your own VPN only, with a
# firewall; never on a public network or other people's devices.
set -euo pipefail
usage() { sed -n '2,11p' "$0"; exit 2; }
[ $# -ge 3 ] || usage
MODEL="$(cd "$2" && pwd)"
ENGINES="${SAKMT_DIR:-$(cd "$(dirname "$0")/../.." && pwd)/sakmt}/engines/colibri"
[ -x "$ENGINES/c/coli" ] || [ -f "$ENGINES/c/coli" ] || { echo "colibri not found at $ENGINES"; exit 1; }
TARGET=colibri
grep -q 'glm5_3\|glm53' "$MODEL/config.json" && TARGET=glm53
grep -q 'deepseek_v4' "$MODEL/config.json" && TARGET=deepseek_v41
make -s -C "$ENGINES/c" "$TARGET" >/dev/null
case "$1" in
  help-with)
    # Only the glm53 engine can limit which interface it listens on.
    [ "$TARGET" = glm53 ] && export CLUSTER_WORKER_BIND="$3"
    exec python3 "$ENGINES/c/coli" cluster worker --model "$MODEL" --advertise-host "$3" --port "${4:-9100}"
    ;;
  serve)
    : "${COLI_API_KEY:?set COLI_API_KEY to any secret first}"
    exec python3 "$ENGINES/c/coli" serve --model "$MODEL" --cluster-workers "$3" \
      --host 127.0.0.1 --port "${API_PORT:-8000}" --ngen "${NGEN:-512}"
    ;;
  *) usage ;;
esac
