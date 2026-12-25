# Development checks

The local hooks and CI share `tools/flea-clippy` and its per-lint baseline.
`tools/flea-commit-rules` and `tools/flea-commit-msg` apply the same policy to commit
ranges and proposed messages respectively.

## Matching versions

hk 2.4.0, Pkl schema 2.4.0 (hk embeds its own package, so no Pkl CLI is fetched),
Clippy 0.1.100 (20ddd01716 2026-11-25) from the Rust 1.100.1 toolchain selected by
`rust-toolchain.toml` when using rustup (distribution Cargo ignores that file),
ast-grep 0.51.0 (the `ast-grep` executable on PATH),
Git 2.47.3 with per-repo legacy shims
(config-based hooks need Git 2.54+, which this tree does not assume).
`tools/flea-hooks-install` refuses any other hk version.

## Install and run

```bash
tools/flea-hooks-install            # per-repo legacy shims only, never global config
HK_PKL_OFFLINE=1 hk validate        # config only
HK_PKL_OFFLINE=1 hk check --all     # full local gate
```

Re-running the installer over its own shims updates them. It refuses to overwrite
a hook file it did not install; move an unrelated hook aside and retry. A set
`core.hooksPath` points outside the repo, so the installer refuses it before
writing anything; linked worktrees without one install normally.

## What each hook runs

Both pre-commit and `hk check` run the following checks:

- Clippy, file budget, `cargo fmt --package flea-gui -- --check`, and [GPUI lint](../tools/gpui-lint.md).
- `tools/flea-ast-grep` ([AST rules](../tools/ast-grep/README.md)) runs the Rust AST rule tests and scans for findings.
- `tools/flea-ci-filter-check`, `tools/flea-dtneeded-check`, and `tools/flea-pkgbuild-parity`.
- `tools/flea-keymap-lint keys.toml --baseline keys.toml` for duplicate chords within a layer.
- `tools/flea-slop-ratchet`.
- `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest tools/test_determinism_tools.py`.

Pre-commit is read-only (`fix = false`, `stage = false`, `stash = "none"`).
Every check waits for the partial-index guard. The commit-msg hook runs the
message adapter with the hook's own `{{commit_msg_file}}` argument and
identity from `git var`; while git records a merge (`MERGE_HEAD` is set,
including the `git commit` that concludes a conflicted one), the adapter judges
the message by the merge policy CI applies to a merge commit.
There is no pre-push hook and no formatter or autofix.

## Partial-staging refusal

The gate commands read the working tree. The guard refuses unstaged changes in
gate and compile inputs, including Rust files, packaging recipes, `Makefile`,
`.config/nextest.toml`, and `.github/workflows/ci.yml`. It also checks untracked and
ignored inputs. Ignored runtime artifacts under `target/` and `.flea-local/` are excluded.

```text
flea-hook-check: refused: <file> is not fully staged, so the hook would judge
working-tree bytes rather than the staged commit; stage it, or remove or restore
it, and retry
```

It never stages, unstashes, or rewrites the index, and it runs only in pre-commit:
`hk check` stays usable with ordinary modified files. Every git failure fails
closed with exit 2. The exact archived-head CI lane remains required.

## Clippy policy

`tools/flea-clippy` runs Clippy once:
`cargo clippy --locked --workspace --all-targets --message-format=json -- -W clippy::correctness`.
A second run with other lint flags would discard the first run's cached results, so both verdicts
come from this one stream:

1. Core `flea` baseline ratchet. Every `correctness` or `suspicious` finding fails, every rustc warning fails, and
   every other lint on the core `flea` package is ratcheted against `tools/clippy-baseline.txt`:
   a risen count fails, a fallen count prints LOWER so the baseline can drop.
2. Strict GUI gate. Any warning or error in `flea-gui`, or in the core library it builds on, fails.
   The findings are in `clippy-gui.log`.

Unknown lints or groups, garbage or malformed stream lines, a missing build-finished or unchecked
flea or flea-gui target, and a nonzero cargo exit are ERROR (exit 2), never green. Only cargo's own reason and
level names are read; note, help and failure-note are skipped, and build-script records carry no
verdict. A span-less warning keys on its text, so distinct findings never collapse into one ratchet
count, and every finding prints with no FAIL line capped. Exit 0 pass, 1 fail, 2 unjudgeable.
Concurrent calls on one OUTDIR serialize on an exclusive lock covering write, run, parse and
publish; the cargo target cache is untouched, only OUTDIR verdict and log artifacts are fenced.
Whole-group allows and MSRV suppression are not offered: `incompatible_msrv` and `zombie_processes`
stay denied.

The baseline is seeded from staging `92e34c1690bda2169160b5744fadd42680a2b502`
under Clippy 0.1.98, recorded at the top of `tools/clippy-baseline.txt`. A baseline
that is not UTF-8, or names a lint outside the driver's own inventory, is ERROR.
A missing `clippy-driver` is ERROR too. Baseline ratchet updates are maintained alongside CI when
Rust lint fixes land.

## Commit-message policy

- **Identity and message shape:** Maintainer commits checked by `tools/flea-commit-rules` require
  GM as author and committer (external contributor PRs keep the contributor's own git author name,
  as described in [CONTRIBUTING.md](../CONTRIBUTING.md#development-and-credit)). Every checked
  commit requires a conventional subject of at most 60 chars, a 2-to-4-line body after one blank
  line, and no AI attribution, em dash, or emoji (frozen Unicode 17 `Emoji_Presentation` ranges).
- **Attribution scanning:** Automated or AI tool attribution phrases and AI/bot credits are
  rejected, while ordinary technical prose and human names pass. See `tools/flea-commit-rules` for
  the exact token and word-boundary rules.
- **Trailers:** At most one trailing `(cherry picked from commit ...)` line and human
  `Co-authored-by: Name <email>` trailers sit outside the 2-to-4-line body budget; misshapen, AI,
  or non-trailing credits are rejected.
- **Hook normalization:** `tools/flea-commit-msg` strips comments and scissors sections identically
  to git and writes the validated canonical message back so the stored commit matches the range
  checker (`tools/flea-commit-rules`). Exit codes: 0 pass, 1 fail, 2 unjudgeable.

## CI authority

GitHub CI always runs file budget, GPUI lint, the pinned Rust AST checks, `zizmor` workflow
auditing, and the deterministic repository checks in Fast checks. The deterministic step includes
the determinism and search benchmark parity test suites. CI checks Rust formatting on Rust changes
and PKGBUILD versions on packaging changes. Script, desktop-entry, and workflow changes run Python
syntax checks, PR policy tests (`tests/test_pr_policy*.py`), ShellCheck on the listed scripts,
desktop entry validation, and `arbitre`. Rust changes also run the Clippy baseline and strict
GUI check, `Build and test`, and `Distro smoke` jobs. The CI filter checks cover embedded Rust
build inputs, and the `DT_NEEDED` check covers source link declarations by default.

`tests/hook-gate.sh` proves the parsers through stub transports (marked STUB) and
the git/hk wiring where the pinned hk exists (marked REAL); the real image Clippy
run with seeded reds runs outside this suite.
