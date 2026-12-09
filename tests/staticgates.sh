#!/usr/bin/env bash
# Run scanner regression checks before the six static gates.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -B tests/staticgates_tests.py
exec python3 -B tests/staticgates.py "$@"
