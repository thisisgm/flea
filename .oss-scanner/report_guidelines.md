# How we would like reports written

One root cause per report. If one flaw is reachable from several places, write one report and list them all.
Aim for one page, in plain Markdown and plain ASCII text. Show unusual bytes in names as escapes such as `\n`
or `\xff`.

## Title

`<component>: <what goes wrong>`, for example `archive extract: hard link member writes outside the destination`.

## Sections, in this order

1. **Summary.** Two or three sentences: the flaw, how it is reached, and what an attacker gains.
2. **Component and affected files.** The binary (`flea`, `flea-gui`, `flea-airdrop`, `flea-airdropd` or a helper
   in `tools/`), then each faulty place as `path:line` with the function name. Give the commit you tested.
3. **Attacker starting position.** What the attacker controls (a file, a folder, an archive, a mounted share, a
   network or radio peer, a local D-Bus caller), what the user must do, and any setting that is not the default.
4. **Reproduction.** Prefer a failing Rust test we can paste into the nearest test module, with the exact
   `cargo test` command. Otherwise give numbered shell steps that start from an empty temporary folder,
   build every input file and end with the observed result. Include the relevant output: the panic,
   the sanitizer report, or the path that was written. Say what should have happened instead.
5. **Impact and severity.** The rating from `threat_model.md` with one sentence of reasoning. Name the boundary
   that was crossed, and say whether the `bwrap` or forked-worker sandbox was active and whether it held.
6. **Suggested fix.** The narrowest change that removes the root cause, and the regression test that proves it.

## Style

- State only what you observed. Mark anything inferred or not reproduced as such.
- Quote the few lines of code that matter, not whole functions.
- Leave out general background on the vulnerability class, and scores without reasoning.
- Reproductions must write and delete only inside their own temporary folder.
