#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")/.."
exec python3 -B tests/test_bench_harness_folio.py "$PWD"
