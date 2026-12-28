#!/usr/bin/env bash
# One entry point for the whole project.
#   ./run.sh demo                 live network with a dashboard
#   ./run.sh hub                  the rental hub with owners and a renter
#   ./run.sh rent                 renting devices for test credit
#   ./run.sh reconnect            check workers come back after a lost link
#   ./run.sh ai MODEL.gguf        a real AI job with Sakmt, on this machine
#   ./run.sh test                 build and run a job on this machine
#   ./run.sh host                 two devices: start on the first
#   ./run.sh join IP BRIDGE CO    two devices: on the second
#   ./run.sh run WORKER_ID        two devices: on the first, second terminal
set -euo pipefail
# Resolve a model path before changing directory.
if [ "${1:-}" = ai ] && [ -f "${2:-}" ]; then
  set -- ai "$(cd "$(dirname "$2")" && pwd)/$(basename "$2")" "${@:3}"
fi
cd "$(dirname "$0")/eyadtscat"
command -v cargo >/dev/null || { echo "install Rust first: https://rustup.rs"; exit 1; }
case "${1:-}" in
  test) exec bash scripts/local-test.sh ;;
  ai) shift; exec bash scripts/ai-test.sh "$@" ;;
  demo) exec bash scripts/demo.sh ;;
  hub) exec bash scripts/hub-test.sh ;;
  rent) exec bash scripts/rent-test.sh ;;
  reconnect) exec bash scripts/reconnect-test.sh ;;
  host|join|run) exec bash scripts/two-devices.sh "$@" ;;
  *) sed -n '2,11p' "../run.sh"; exit 2 ;;
esac
