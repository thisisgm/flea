#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
bin=${FLEA_BIN:-${CARGO_TARGET_DIR:-$PWD/target}/debug/flea}
exec python3 -B tests/slow-server-recovery.py "$bin" -v
