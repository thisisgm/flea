# Contributing to Flea

Flea is built and maintained by one person with a clear vision: a fast, native Linux file manager
with a small, cohesive core.

Review capacity is the bottleneck, not code. It takes more effort to review and maintain a pull
request than it does to generate one.

**What is always welcome:**
- Bug fixes (crashes, regressions, broken behavior) with reproducible steps and a regression test.
- Performance improvements with clear before and after measurements.
- Plugin-system hooks that let third-party plugins build more without bloating core
  ([PLUGINS.md](PLUGINS.md)).

**What we are NOT interested in (and will close):**
- UI or feature additions that can live as a plugin (action wheels, cloud providers, sync badges,
  specialized workflows) unless explicitly asked for in core. Build a plugin under
  [PLUGINS.md](PLUGINS.md) or propose the missing plugin hook instead.
- One-off keybind requests or custom key presets. Custom keybinds are tracked under
  [#435](https://github.com/thisisgm/flea/pull/435).
- Unrequested UI overhauls or sweeping refactors.

A PR that follows every rule below can still be closed. Opening a PR does not guarantee a review
or a merge.

## The best way to help

Help keep the tracker clean:
- **Duplicates:** comment with a link to the original issue or PR.
- **Already fixed:** if an open issue no longer reproduces on `main` or the latest release, comment
  with the version so it can be closed.
- **Existing PRs:** a reaction or test report on an open PR is always better than opening a
  duplicate PR.

## Reporting a bug

Try the [latest release](https://github.com/thisisgm/flea/releases/latest) and `main` first.
**Issues already fixed there, and bug reports without reproducible steps or proof (logs or a
screen recording), are closed immediately.**

Open an issue with the bug report form (one bug per issue) and include:
- exact steps from a fresh Flea window, with the shell commands that create any files needed,
- a screenshot or screen recording (`Print` takes a screenshot, `Alt+Print` records the screen),
- the output of `flea --version`, `omarchy-version` and `omarchy-theme-current`,
- logs: `coredumpctl info` for a crash, or `journalctl --user -b` / stderr for an error.

Report security issues through the [security policy](SECURITY.md), never in a public issue.

## Requesting a feature

Before filing a feature request, check [PLUGINS.md](PLUGINS.md). UI and feature requests that can
be built as a plugin are closed in favor of the plugin system unless explicitly wanted in core.
New keybind requests are redirected to custom keybinds ([#435](https://github.com/thisisgm/flea/pull/435)).

If a request belongs in core (or asks for a missing plugin hook), describe the problem you are
trying to solve, not only the control you picture. Flea keeps defaults stable, so new options
usually ship off.

## Rules for pull requests

These rules apply to every pull request. PRs that break them are closed rather than cleaned up by
the maintainer:

### 1. Open as a Draft PR first (24-hour window)

Every pull request must be opened as a **Draft PR** first. Comment `@greptileai review` if
automated review has not run on the draft yet. Do not mark it Ready for review until:
- all CI checks pass, and
- Greptile scores it **5/5** with every review thread addressed and resolved (if a finding is a
  false positive, reply explaining why it does not apply and re-run `@greptileai review`).

A PR opened as Ready (or marked Ready) before CI is green and Greptile reaches 5/5 is **closed
immediately**. A Draft PR that stays open for more than **24 hours** after CI and Greptile first
report without meeting this bar is **closed**.

### 2. Before and after screenshots for every UI change

Any pull request that changes how Flea looks (views, menus, dialogs, themes, Settings rows, chrome,
overlays) must include before and after screenshots in the PR body (or a short video for motion or
timing). Upload them to the PR; do not commit them to `main`. **UI PRs without screenshots are
closed immediately.**

### 3. Address every automated review finding yourself

When Greptile flags issues on your PR, fix them (or reply clearly explaining why a finding does
not apply and re-run `@greptileai review`) and resolve the threads yourself. **PRs where review
findings are left for the maintainer to clean up are closed.**

### 4. One problem per PR, with real proof

- Fix one problem, rebased on the latest `main`, with its issue linked when there is one. Cleanup
  and unrelated formatting go in separate PRs.
- Show real proof, not just "tests pass": include a regression test that fails without your fix
  (or before/after measurements for performance PRs) and run `./tests/run-all.sh` / relevant
  suites before marking Ready.
- Follow Flea's existing design and file-size budgets (`tools/flea-file-budget`).

### 5. Keep the queue manageable

- **3 open PRs per person.** A fourth open PR is closed; open it again once one of your open PRs
  merges or closes.
- **Keep your PR mergeable.** A PR with merge conflicts that stays un-rebased for 7 days is
  closed.
- **No spam or hostility.** Automated PR spam, repeated pings, or arguing over closures will
  result in a block.

## Development and credit

The optional local hooks are described in [development checks](docs/development-checks.md),
[README.md](README.md#build) covers building Flea, and [the protocol guide](docs/protocol.md)
documents the backend.

When a pull request lands, your commits keep your name. Fixes on top arrive as separate commits,
and work that is reimplemented credits you with a `Co-authored-by` line.
