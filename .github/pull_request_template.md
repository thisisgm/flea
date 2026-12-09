## What and why

<!-- Fix one problem, link the issue (e.g. "Fixes #123"). UI/feature changes that can live as a plugin belong under PLUGINS.md. Performance PRs with measurements are always welcome. -->

## Proof

<!-- REQUIRED for any visual, theme, layout or Settings change: upload before and after screenshots (or a short video for motion/timing) here. UI PRs without screenshots are closed immediately. For bug fixes, show the regression test or steps that fail before and pass now. For performance PRs, include before and after measurements. -->

## Checks

- [ ] Opened as a **Draft PR** first (24h window after CI and Greptile first report); marking Ready only after CI passes and Greptile scores **5/5**
- [ ] Rebased cleanly on latest `main` (within the 3 open PRs per person limit)
- [ ] Confirmed this belongs in core rather than a plugin (`PLUGINS.md`)
- [ ] Before and after screenshots uploaded (required for any visual or UI change)
- [ ] Every automated review finding (Greptile) addressed and resolved by the author
- [ ] Relevant suites pass (list exact commands and results above)
- [ ] Tested by hand on Omarchy in every view touched
