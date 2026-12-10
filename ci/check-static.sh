#!/usr/bin/env bash
set -euo pipefail

case "${1:?expected ast-grep, actionlint or shellcheck}" in
  ast-grep)
    archive="$RUNNER_TEMP/app-x86_64-unknown-linux-gnu.zip"
    curl --fail --silent --show-error --location --retry 3 \
      https://github.com/ast-grep/ast-grep/releases/download/0.51.0/app-x86_64-unknown-linux-gnu.zip \
      --output "$archive"
    printf '%s  %s\n' a7eead5552d3a8daad70f5d50d935da44bd0c138e946b5b0a96b1d38169fa639 "$archive" | sha256sum --check
    unzip -oq "$archive" ast-grep -d "$RUNNER_TEMP"
    PATH="$RUNNER_TEMP:$PATH" PYTHONDONTWRITEBYTECODE=1 tools/flea-ast-grep
    ;;
  actionlint)
    archive="$RUNNER_TEMP/actionlint_1.7.11_linux_amd64.tar.gz"
    curl --fail --silent --show-error --location --retry 3 \
      https://github.com/rhysd/actionlint/releases/download/v1.7.11/actionlint_1.7.11_linux_amd64.tar.gz \
      --output "$archive"
    printf '%s  %s\n' 900919a84f2229bac68ca9cd4103ea297abc35e9689ebb842c6e34a3d1b01b0a "$archive" | sha256sum --check
    tar -xzf "$archive" -C "$RUNNER_TEMP" actionlint
    "$RUNNER_TEMP/actionlint" .github/workflows/*.yml
    ;;
  shellcheck)
    shellcheck -x \
      packaging/flea-bin-tarball packaging/flea-source-tarball \
      tools/flea-file-budget tools/flea-framecap-build tools/flea-searchbench/engine/run.sh \
      tools/flea-bench-tui/lf/cleaner.sh tools/flea-bench-tui/lf/previewer.sh \
      tools/theme-golden/run.sh tools/vendor-js/build.sh \
      ci/check-static.sh ci/visual/lane/mac_info.sh ci/visual/lane/motion.sh \
      tests/budget.sh tests/package.sh tests/staticgates.sh tests/tool-preflight.sh
    ;;
  *)
    printf '%s: unknown mode %s\n' "${0##*/}" "$1" >&2
    exit 2
    ;;
esac
