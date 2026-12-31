#!/usr/bin/env bash
# Run registered headless suites. --bench runs the benchmark contracts without builds.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1

# Omarchy exports gtk3, whose platform theme opens a display even for offscreen Qt, so the headless suites take Qt's generic theme.
export QT_QPA_PLATFORMTHEME=generic
export PYTHONDONTWRITEBYTECODE=1

if [ "${1:-}" != --bench ]; then
    # Both profiles unconditionally, the debug binary for the suites that drive it and the release one for thumbs.sh: an `[ ! -x <path> ]` guard is satisfied by a stale binary from an older commit, and measured on 2026-09-05 the debug and release hashes were unchanged across a whole run-all over edited source.
    printf 'run-all: building target/debug/flea, the debug-binary suites need it\n'
    cargo build -q || { printf 'run-all: cargo build failed, nothing else was run\n' >&2; exit 1; }
    printf 'run-all: building target/release/flea, thumbs.sh needs it\n'
    cargo build -q --release || { printf 'run-all: release build failed, nothing else was run\n' >&2; exit 1; }
    printf 'run-all: building the headless IPC surface\n'
    cargo build --locked -q -p flea-gui --example ipc-fixture || { printf 'run-all: IPC fixture build failed\n' >&2; exit 1; }

    cargo build --locked -q -p flea-gui || exit 1
fi
# With it gui-ipc also opens a real window.
export FLEA_GUI_BIN="${FLEA_GUI_BIN:-${CARGO_TARGET_DIR:-$PWD/target}/debug/flea-gui}"

# Headless suites in execution order.
headless="
aur-versions preview-quality jobs rclone rclone-ci gpui-lint gpui-gates keymap-gen runall-rule staticgates charts budget
pkgrel-check sandbox capability-ownership gio-auth gvfs ops empty-trash fatcopy modes update
locale protocol viewerorder-backend portal archive archive-threat unzip-progress thumbs thumbs-exec
trashthumb-backend uistate media filemanager1 markdown-figures acceptance-matrix mtp-scan
fs-matrix-smoke touchpad-tool hyprdispatch pointer-glide-proof menu-backend-hunt figure-package
remote-start shelf-add-queue trash-locations shelf-mark shelf-toggle grid-tag-scroll html-preview
g1-12 g2-mn1 g2-pl3 g2-sr1 g2-pv2-md g2-pv2-web g2-pv2-office
raw-corpus gpui-spinner gui-ipc gpui-theme-gate tui-cwd tui-battery tui-detail tui-owner-stall slow-server-recovery
rename-lag field-write-guard field-perf-gate field-prefetch-park tui-wake field-entrant-sweep field-tui-frame
spinner-still unlock-lsblk-shim field-instant search-rawnames portal-startup
portal-startup-abort tui-quit-playing tui-editor-stop mountfail-image mpris code-engine
field-launch-order field-strata-src raw-fixture volume-udisks properties-multi properties-races
print-office-real native-transport native-transport-r1 search-ci-lint searchprior-ci
i18n-quality third-party-licenses gpui-capture-smoke gpui-visual-scenes gui-render-fallback
g2-op1 g2-op2 g2-dg1 g2-mn2 g2-pv2 g2-pl1 g2-st2 field-product field-localsearch cli-contract
cli-contract-mutations legacy-upgrade legacy-helpers state-compat chooser-replies
ui-uish-common-observers ui-gpui-headless bench-fleet-contract strata-bench bench-harness-gpui bench-harness-folio
bench-markdown-matrix g2-sr2 search-fb5 bench-field-work bench-gate-provenance fs-instrument
startup-order-tool bench-b3-capture native-runtime prove-ci-runner bench-raw-corpus-contract
tool-preflight opr-recipe slop-ratchet bench-thumbs nvidia-gpui unicode-tables
"
# Sample input: "FAIL x", "suite: FAIL x" and "a FAIL: x" match, "ok FAILED" and "xFAIL x" do not; the flea-ci contract.
fail_line='(^|[: ])FAIL[: ]'
failed=0
ran=0

selected=$headless
if [ "${1:-}" = --bench ]; then
    selected=bench
    for name in $headless; do
        case $name in bench-*|field-*|strata-bench|capability-ownership|runall-rule) selected="$selected $name" ;; esac
    done
fi
for name in $selected; do
    suite="tests/$name.sh"
    [ -x "$suite" ] || { printf '  %-14s FAIL   no executable at %s\n' "$name" "$suite"; failed=$((failed + 1)); continue; }
    out=$("./$suite" 2>&1)
    rc=$?
    ran=$((ran + 1))
    # The suites do not share a summary format, so the last non-empty line is quoted as-is
    # rather than parsed into a number this script would then have to keep true.
    last=$(printf '%s\n' "$out" | grep -v '^[[:space:]]*$' | tail -1)
    # Exit status and output must agree: a suite that exits 0 over a FAIL line still failed.
    printed=""
    # A here-string, not a pipe: grep -m1 closing a pipe early kills the writer, and pipefail then drops a line it found.
    [ "$rc" -ne 0 ] || printed=$(grep -a -m1 -E "$fail_line" <<< "$out") || printed=""
    if [ "$rc" -eq 0 ] && [ -n "$printed" ]; then
        printf '  %-14s FAIL   rc=0 but its output holds a FAIL line: %s\n' "$name" "$printed"
        failed=$((failed + 1))
    elif [ "$rc" -eq 0 ]; then
        printf '  %-14s ok     %s\n' "$name" "$last"
    else
        printf '  %-14s FAIL   rc=%s  %s\n' "$name" "$rc" "$last"
        failed=$((failed + 1))
    fi
done

# Named, not run: each needs something this script cannot assume it has. One list, read twice: it
# is printed here and it is what the audit below checks, so a suite cannot be quietly excluded.
not_run="
native-transport-gpui|needs a native display or Xvfb and the stage native picker entry
x11-held-keys|needs Xvfb, xdotool and the built GPUI window
rename-timing|is a manual twenty-run protocol timing diagnosis through the host broker
bench|is a separate headless benchmark-contract suite
package|needs a real makepkg archive in FLEA_PACKAGE_FILE
license-policy|needs cargo-deny, which the CI image does not carry, so it runs by name on a host that has it
hook-gate|standalone pinned-hk hook proof, verified separately in a marked Git fixture
ui-tui|is a standalone native TUI proof that needs the display and owns the display lock
fs-matrix|needs root, loop devices and the mkfs tools for the loop-mount half; fs-matrix-smoke runs the rest
fs-stick-images|needs root, loop devices, sfdisk and the mkfs tools to write the stick layouts
headless-commons|is the shared OEM Commons fixture library sourced by the offscreen suites, and judges nothing
strata-fixtures|writes the full 6 GiB disk fixture and needs magick and ffmpeg, so it runs by name before a native bench
m9_integ_b1_missing_trials_never_pass_full_coverage|is run by strata-bench.sh, so the headless list runs it once
ui-captures-mountfail|provides the image builder exercised by mountfail-image.sh
ui-captures-unlock|provides helpers exercised by unlock-lsblk-shim.sh and mountfail-image.sh
ui-trash|provides helpers exercised by trash-locations.sh
"

printf '\nNot run here, and why:\n'
named=""
while IFS='|' read -r name reason; do
    [ -n "$name" ] || continue
    named="$named $name"
    if [ "$name" != bench ] || [ "${1:-}" != --bench ]; then
        printf '  %-16s %s\n' "$name.sh" "$reason"
    fi
done <<EOF
$not_run
EOF

# Every suite in tests/ is in one of the two lists. A new one in neither is invoked by no file and
# mentioned by none, which is the state picker.sh shipped in, so it fails this runner rather than
# waiting for somebody to notice the directory listing is longer than the report.
orphans=""
for suite in tests/*.sh; do
    name=${suite#tests/}
    name=${name%.sh}
    [ "$name" = run-all ] && continue
    case " ${headless//$'\n'/ } $named " in
        *" $name "*) continue ;;
    esac
    orphans="$orphans $name"
done
if [ -n "$orphans" ]; then
    printf '\nrun-all: FAIL suite(s) that no list runs and no line names:%s\n' "$orphans"
    failed=$((failed + 1))
fi

# Last, so it counts the audit above as well as the suites: a tally printed before the last check
# ran is the same wrong green this runner was written to stop.
printf '\nrun-all: %d suite(s) run, %d failed\n' "$ran" "$failed"

exit "$failed"
