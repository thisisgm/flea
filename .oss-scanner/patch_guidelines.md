# How we would like patches made

## Size and scope

- Fix the root cause in the narrowest responsible place. If several callers share the flaw, fix the shared
  helper once instead of guarding each caller.
- One problem per patch. No refactoring, renaming, reformatting or dependency changes beyond what the fix needs.
- Keep existing behavior for valid input, including names that are not UTF-8.
- Fail closed: when a check or a sandbox cannot be set up, refuse the job with a clear error.

## Code style

- Rust files have a hard limit of 400 lines, checked by `tools/flea-file-budget`. A file already at its limit
  gets a new module beside it. Do not raise a recorded limit or squeeze code to fit.
- No new `unsafe` unless there is no safe way. If it is unavoidable, keep the block minimal and put a
  `// SAFETY:` comment above it stating the invariant and bounds.
- No `.unwrap()`, `.expect()`, `panic!()` or unchecked indexing in production code. Return the error the
  surrounding code already uses. Tests may unwrap.
- Prefer descriptor-relative calls and no-follow opens over checking a path and then using it.
- Start programs with argument lists, never a shell string.
- Comments are rare and one line long: the reason, not a description of the code.
- Plain ASCII only in code, comments and messages. Write other characters in tests as escapes.

## Tests

- Add a regression unit test that fails before the fix and passes after it. Put it in the nearest existing
  `*_tests.rs` file or test module, and name it after the behavior it protects.
- Tests write only inside their own temporary folder, and need no network, display or root access.

## Before you finish

Run these from the repository root. All of them work offline:

```
cargo fmt -p flea-gui
cargo clippy --workspace --all-targets -- -D warnings
cargo test --locked --lib
cargo test --locked -p flea-airdrop
tools/flea-file-budget
tools/flea-slop-ratchet
```

Format only `flea-gui` with `cargo fmt`. In the other crates, match the surrounding code by hand.
For a patch in `src/backend/` or `src/tui/`, also run `cargo test --locked --bin flea <module>`. For one in
`crates/flea-gui/`, run `cargo test --locked --workspace --lib <module>`.

## Branch and commit message

- Patch against `main`.
- Subject in the form `fix(area): what changed`, at most 60 characters, for example
  `fix(archive): refuse hard links that leave staging`.
- Body of two to four lines: what was wrong, and what the fix does. No trailers.
