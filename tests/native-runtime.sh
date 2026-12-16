#!/usr/bin/env bash
# Check the retained GPUI archive scene manifest contract.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -B tests/native/g2/op2-scenes.py
