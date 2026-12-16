#!/usr/bin/env bash
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
nix_global_flags=(
  --extra-experimental-features "nix-command flakes"
  --option allow-import-from-derivation false
)
nix_lock_flags=(
  --no-update-lock-file
)

echo "==> Checking flake metadata (read-only lock)"
nix "${nix_global_flags[@]}" flake metadata "${nix_lock_flags[@]}" "path:$repo" >/dev/null

echo "==> Evaluating Home Manager matrix and rust-toolchain.toml parity"
FLEA_REPO="$repo" nix "${nix_global_flags[@]}" eval --impure --json \
  --file "$repo/tests/home-manager.nix" \
  --apply 'f: f { flakePath = builtins.getEnv "FLEA_REPO"; }'

echo "==> Building package (with installCheckPhase)"
nix "${nix_global_flags[@]}" build "${nix_lock_flags[@]}" "path:$repo#default" --no-link --print-build-logs

echo "==> Building Home Manager default variant (installDesktopServices = false)"
FLEA_REPO="$repo" nix "${nix_global_flags[@]}" build "${nix_lock_flags[@]}" --impure --no-link --print-build-logs \
  --expr 'let flake = builtins.getFlake ("path:" + builtins.getEnv "FLEA_REPO"); in flake.packages.${builtins.currentSystem}.default.override { installDesktopServices = false; }'
echo "NIX_FLAKE_HM_VARIANT_PASS"

echo "==> Running flea --version via nix run"
version=$(nix "${nix_global_flags[@]}" run "${nix_lock_flags[@]}" "path:$repo#default" -- --version)
# Sample input: version = "0.5.0"
want=
while IFS= read -r line; do
  if [[ $line =~ ^version[[:space:]]*=[[:space:]]*\"([^\"]+)\" ]]; then
    want=${BASH_REMATCH[1]}
    break
  fi
done < "$repo/Cargo.toml"
if [[ -z "$want" || "$version" != "$want" ]]; then
  echo "nix run flea --version returned '$version', expected '$want'" >&2
  exit 1
fi
echo "NIX_FLAKE_VERIFY_PASS version=$version"
