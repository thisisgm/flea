# Headless search instrument

Run `python3 -B tools/flea-searchbench/campaign.py` on East2, West or minipc. The standalone Cargo launcher for the host broker also forwards to this entry point. Build and preflight default to the current Git HEAD. Pass the same `--candidate-rev REV` to both when testing a different commit. `--build-stage` builds a scratch archive of that revision with the metrics patch, matcher and walker seams, using the candidate's workspace manifest and lockfile. Populate Cargo's cache before the locked offline build.

Run `FINDBENCH_CURRENT_SOURCES=/absolute/path tools/flea-searchbench/engine/build.sh [REV]` with clean `fff`, `fsearch` and `fsearch-nd` clones under that root. `upstream-inputs.json` records the current tags and commits plus historical adapter imports. All fff profiles use the same upstream build. The rebuilt `flea-0.3.12` anchor uses its tagged source and lock. The standalone engine runner's optional 682-entry `source` fixture still uses its historical clones via `FINDBENCH_SOURCES`. To restrict the standalone runner to a subset of `engine/profile` pairs (for example `FINDBENCH_CONFIGS=flea/native,fff/bare,fsearch/native,fsearch-nd/linux-core`), pass `FINDBENCH_CONFIGS`; invalid or empty filters fail before negative controls run, and the active list is written to `environment.json`.

`--prepare` creates or verifies the registry under `--corpus-root` (default `/home/gm/flea-work/bench-corpora`). The 4,902-entry `flea-source` corpus keeps its fixed source commit and identity hash independently of the candidate. Supply `--flea-bin` from `--build-stage`, and the inputs for the selected stages:

| Stage | Other inputs |
| --- | --- |
| engine | `--engine-build` |
| match | `--matcher-bin`, `--fzf` |
| walk | `--walker-bin`, `--fd`, `--rg` |
| contents | `--rg` (executable named `rg`) and the populated `flea-source` fixture |

`--build-rosters` builds the locked matcher and walker. `--preflight` verifies the candidate revision, build and binary receipts, and native library resolution before collecting any samples. It records the exact CLI version output and SHA-256 for each external binary. `upstream-inputs.json` lists the upstream CLI releases to use for a latest-version run. `--cpus 2` and `--cpus 4` select the matched budget and reserve one additional CPU for the client.

Every rival gets alternating A/B and B/A pairs, two five-pair pilots, and at least 30 measured pairs. Named engine profiles retain their matched Flea profiles. `runs.jsonl` records per-process metrics, pair order and host load. p50 uses the median. p90, p95 and p99 use nearest ranks within each process. `summary.json` uses run-clustered bootstrap intervals. A speed win requires matched runs, both pilots and a paired interval clearing the larger of twice the pilot shift and instrument resolution. Load above 4 is flagged. Legacy top-350 reciprocal target rank and exact inventory coverage remain separate from speed.

Engine runs measure settled wall and supported native core clocks. The original typed prefix trace retains its own percentiles. Backspace, empty reset and multi-token tracks have separate rows, and startup measures open to first result on a fresh session. Indexed and post-query PSS and peak RSS (Linux VmHWM) are sampled before full-rank and inventory audits. Post-close PSS uses the same live backend after those audits and three seconds after acknowledged search close, so it includes any memory retained across audits. Rivals whose close exits the process have no post-close PSS reading. Matcher memory retains its process-tree boundary. The walker reports index timing and census, including the files-only ripgrep diagnostic.

Select `--stages engine,match,walk,contents` for a contents comparison. Flea's backend contents query is compared with ripgrep on the populated source corpus using the same literals, flags and CPU budget. Flea uses a resident backend that publishes file results. The ripgrep clock includes process spawn and capture of its JSON output. Pairs must agree on nonzero matched-file counts for each literal.

Pass `--accuracy-gate /path/to/accuracy_bench.py` to run the golden-query evaluator after speed collection, using the same verified candidate and three pinned engine binaries. It uses the evaluator's sibling `queries.json` by default, or `--accuracy-queries PATH`. The selected suite supplies the expected counts. The report is saved as `accuracy.json` and the floor verdict goes in `completion.json`. Failed accuracy makes the campaign exit nonzero.

Warm and cold collection share the same validated host receipt contract. Cold collection requires noninteractive cache-drop permission on the measurement host. For external cold control, pass `--external-cold-helper` and run `cold-controller.py RUN_ROOT` on that same host once the marked run directory exists. For a container run, mount the run and corpus roots at their host paths and use the same UTS namespace. `--output DIRECTORY` selects an exact new run directory.

Passive watcher freshness and worker-idle cancellation lack suitable engine clocks. GUI repaint latency is measured separately by `tools/flea-field-search`.
