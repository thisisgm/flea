# Flea Rust rules

Run from the repository root with ast-grep v0.51.x:

```sh
ast-grep scan --config tools/ast-grep/sgconfig.yml
```

The backend file-open rule warns while existing callers migrate to checked
regular-file reads.
