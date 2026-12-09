# Flea Rust rules

Run `tools/flea-ast-grep` from the repository root with ast-grep 0.51.0
on PATH. It runs the rule snapshots and checks the scan findings.

```sh
ast-grep test --config tools/ast-grep/sgconfig.yml
ast-grep scan --config tools/ast-grep/sgconfig.yml
```

The backend file-open rule warns during migration to checked regular-file reads.
The filename rule checks syntax it can identify as filesystem names. Its
existing matches are counted by file and exact expression in
`lossy-baseline.json` so the lint rollout preserves current path handling.
The gate rejects additional matches, including extra copies of a listed call.
Drop entries when migrating their callers to byte-preserving paths.
