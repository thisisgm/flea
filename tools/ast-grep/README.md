# Flea Rust rules

Run `tools/flea-ast-grep` from the repository root with ast-grep 0.51.0
on PATH. It runs the rule snapshots and checks the scan findings.

```sh
ast-grep test --config tools/ast-grep/sgconfig.yml
ast-grep scan --config tools/ast-grep/sgconfig.yml
```

The backend file-open rule warns during migration to checked regular-file reads.
The filename rule checks syntax it can identify as filesystem names. Its
existing matches are counted by file and whitespace-normalized expression in
`lossy-baseline.json` so the lint rollout preserves current path handling.
The gate rejects additional matches and unused baseline entries. Drop entries
when migrating their callers to byte-preserving paths.

The temporary-file rule uses the nearest preceding simple `let` for the
operand's name in the current or an enclosing block, up to the current
function or closure. It checks inline OpenOptions flags and a fresh bound
builder configured by one flag-setting statement in the same block. The
bound check requires those two statements to be the last uses of the builder
before `open`. Both forms look for a literal `true` write flag and allow
`create_new(true)`. The rule does not track assignments, aliases, or flag
changes spread across multiple statements.
