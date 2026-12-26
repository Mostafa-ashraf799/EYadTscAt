#!/usr/bin/env bash
# Fetches sakmt/engines (colibri, kimi-k3-in-c) from the Sakmt repository.
# Only needed for `coli serve` and scripts/split-model.sh.
set -euo pipefail
cd "$(dirname "$0")"
[ ! -e sakmt/engines ] || { echo "sakmt/engines is already there"; exit 0; }
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
git clone -q --depth 1 https://github.com/Mostafa-ashraf799/Saa-n-Kmt-Ai-core "$tmp/repo"
tar -xJf "$tmp/repo/Sakmt-core.tar.xz" -C sakmt --strip-components=1 Sakmt-core/engines
echo "done: sakmt/engines"
