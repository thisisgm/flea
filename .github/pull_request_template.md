## What and why

<!-- Fix one problem, link the issue (e.g. "Fixes #123"). UI/feature changes that can live as a plugin belong under PLUGINS.md. Performance PRs with measurements are always welcome. -->

## Proof

<!-- For visual GUI or TUI changes, upload before and after screenshots here or a short video for motion or timing. For fixes, give the failing steps and a regression test that fails before and passes after, or explain the CI constraint and show both states by hand. For performance claims, give comparable before and after measurements covering the affected workers. -->

## Checks

<!-- Until January 13, comment @coderabbitai review if review has not run or the rate limit clears.
The 24-hour draft window starts when both CI and CodeRabbit have first reported.
CodeRabbit cannot auto-approve changes to crates/flea-airdrop/src/daemon/**,
crates/flea-airdrop/src/radio/**, packaging/install.sh, tools/flea-udisks, .github/**,
or review configuration and policy scripts. The review command cannot override these paths.
Ask a maintainer to approve the latest commit if CodeRabbit withholds approval for a
protected path or risk. Review-policy and workflow changes require maintainer takeover. -->

- [ ] Opened as a **Draft PR** first and waited for green CI and approval of the latest commit from CodeRabbit or a maintainer other than the PR author before marking Ready
- [ ] Rebased cleanly on latest `main`
- [ ] Confirmed this belongs in core rather than a plugin (`PLUGINS.md`)
- [ ] Before and after screenshots or a short motion video uploaded if the change is visual
- [ ] Every review thread addressed and resolved by the author
- [ ] Relevant suites pass (list exact commands and results under Proof)
- [ ] Tested by hand (Omarchy, or name your desktop) in every view touched
