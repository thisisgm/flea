# GPUI design review

The [GPUI Kit design guides](https://gpui-kit.com/docs/design-guides/) are Flea's
design standard. Read them before changing the UI and at the start of every
review round. On resuming work, reread this section and the last round's findings.
Identify the task a change improves, then verify it against the original UI.
Preserve what already works. A score or contrast measurement alone does not
justify adding another cue.

- Show each state once. Keep the full-row highlight in menus, submenus and
  Settings. Never add an inset box around a highlighted row, icon or slider.
  Use the existing track and thumb for volume focus and the text selection
  fill for rename. Avoid extra dots, badges, stripes and underlines. Retain
  functional boundaries, keyboard focus, IME composition and drag targets.
- Fix legibility in the existing foreground, fill or weight. Keep focus,
  selection and hover distinguishable. Hover must leave keyboard actions on
  their current target, except in popup and context menus (decided 2026-12-13).
  These menus always move their single active highlight and open submenus when
  the pointer crosses into a different enabled row, regardless of Highlight
  on hover. Motion within a row leaves keyboard and wheel targets untouched.
  Give each built-in Settings option a distinct, meaningful icon. Check the
  rendered artwork as well as the icon name.
- Trace shared painters to every caller. Compare original and candidate
  native captures at the same scale. Exercise rest, hover, press, keyboard
  focus, selection, disabled state, editing and dismissal where applicable.
  Check that the original appearance and keyboard target return on exit.
- In a whole-app round, cover toolbars, paths, tabs, headers, the full Home
  sidebar, List, Columns, Grid, Dual, previews, Quick Look and media controls,
  picker, Settings sections and search, menus, editors, search and filters,
  dialogs, Trash, Network, drives, transfers, empty, loading and error states,
  and the status bar. Check narrow and wide layouts, text scaling, long and
  mirrored labels, light, dark and glass themes.
- Record evidence and gaps by surface. A new inner frame, duplicated cue or
  unverified required state blocks approval. Recheck the affected interaction
  and all shared callers after a fix.
