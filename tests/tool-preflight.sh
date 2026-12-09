#!/bin/bash
# Check field benchmark dependency refusals with setup stubbed.
set -euo pipefail
cd -- "$(dirname -- "$0")/.."
python3 -B tests/tool-preflight.py
printf '%s\n' 'tool-preflight: PASS'
