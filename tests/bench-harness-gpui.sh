#!/usr/bin/env bash
set -euo pipefail
exec python3 -B "$(dirname "$0")/test_bench_harness_gpui.py"
