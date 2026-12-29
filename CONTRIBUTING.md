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

**What will be closed:**
- UI or feature additions that can live as a plugin (action wheels, cloud providers, sync badges,
  specialized workflows) unless explicitly asked for in core. Build a plugin under
  [PLUGINS.md](PLUGINS.md) or propose the missing plugin hook instead.
- One-off keybind requests or custom key presets. User keybinds are already configurable in
  `$XDG_CONFIG_HOME/flea/keys.toml` (see [PLUGINS.md](PLUGINS.md#custom-keys-and-menu-action-keys)).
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
**Issues already fixed there, and bug reports without reproducible steps or proof (a screenshot,
screen recording, or logs), are closed immediately.**

Open an issue with the bug report form (one bug per issue) and include:
- exact steps from a fresh Flea window or terminal session, with the shell commands that create any files needed,
- a screenshot or screen recording (on Omarchy, `Print` takes a screenshot and `Alt+Print` records the screen),
- the output of `flea --version` plus `omarchy-version` and `omarchy-theme-current` (or on other desktops: distro, desktop or compositor, and Wayland or X11),
- logs when relevant: `coredumpctl info` for a crash, or `journalctl --user -b` / stderr for an error.

Report security issues through the [security policy](SECURITY.md), never in a public issue.

## Requesting a feature

Check "What will be closed" above before filing a feature request (plugin candidates and one-off
keybind requests are closed).

If a request belongs in core (or asks for a missing plugin hook), describe the problem you are
trying to solve, not only the control you picture. Flea keeps defaults stable, so new options
usually ship off.

## Rules for pull requests

These rules apply to every pull request. PRs that break them are closed rather than cleaned up by
the maintainer:

### 1. Open as a Draft PR first (24-hour window)

Every pull request must be opened as a **Draft PR** first. Until January 13, CodeRabbit handles
automated review while Greptile credits are paused. Comment `@coderabbitai review` to request a
review if one has not run, or retry after the rate limit clears. Keep the PR in Draft until all
CI checks pass, CodeRabbit or a maintainer other than the PR author submits an **approval**
for the latest commit, and you have addressed and resolved every review thread. For a false
positive, mention `@coderabbitai` in the thread and explain why. The gate checks submitted
GitHub reviews for approval.

The policy sweep closes PRs opened as Ready or marked Ready before meeting these requirements.
It closes incomplete drafts **24 hours** after both CI and CodeRabbit first report.

CodeRabbit cannot auto-approve changes to `crates/flea-airdrop/src/daemon/**`,
`crates/flea-airdrop/src/radio/**`, `packaging/install.sh`, `tools/flea-udisks`, `.github/**`,
the CodeRabbit and Greptile configuration, or the PR policy scripts. It also withholds approval
when it rates the change critical or has no current risk assessment. Ask a maintainer to approve
the latest commit while the PR is still in Draft. The review command cannot override these
restrictions. Review-policy and workflow changes require a maintainer to take over the change.

### 2. Before and after screenshots for every UI change

Any pull request that changes how Flea looks (views, menus, dialogs, themes, Settings rows, chrome,
overlays) must include before and after screenshots in the PR body (or a short video for motion or
timing). Upload them to the PR; do not commit them to `main`. **UI PRs without screenshots are
closed immediately.**

### 3. One problem per PR, with real proof

- Fix one problem, rebased on the latest `main`, with its issue linked when there is one. Cleanup
  and unrelated formatting go in separate PRs.
- Show real proof, not just "tests pass": include a regression test that fails without your fix
  or explain the concrete CI constraint and show the failing and fixed behavior by hand.
  For a performance PR, include comparable before/after measurements that cover the affected
  workers. Run `./tests/run-all.sh` or the relevant suites before marking Ready.
- Follow Flea's existing design and file-size budgets (`tools/flea-file-budget`).

### 4. Keep the queue manageable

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
