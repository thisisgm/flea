# Flea MCP server

Run `flea mcp` as a local stdio server. It needs no graphical display of its
own. It finds Flea windows in the same user's `XDG_RUNTIME_DIR`. Start a Flea
window in that session before calling a window tool.

```json
{
  "mcpServers": {
    "flea": {
      "command": "flea",
      "args": ["mcp", "--read-only"]
    }
  }
}
```

Use the installed binary's absolute path if the client has a different
`PATH`. Use `--pid PID` to set a default window, `--read-only` to enforce
Tier 0 at the adapter, and `--help` to print CLI usage.

An explicit tool `pid` takes precedence over `--pid`. With neither, Flea
selects a sole responding endpoint. When more than one window is running, use
`flea_windows` to choose a PID. Pickers are listed with role `picker`.
`flea_windows` lists all responding endpoints and adds `pinned_pid` when
`--pid` is present. A busy endpoint may appear with just its PID.

## Tools

Each tool accepts an object. Unlisted properties are rejected. All fields
are optional except that `flea_wait` requires at least one predicate.
An integer described as unsigned is in the range 0 through 2^64 - 1.
A `pid` is a positive integer up to 2^31 - 1.

| Tool | Input fields | Result |
| --- | --- | --- |
| `flea_windows` | Empty object | `{"windows":[{"pid":1234,"role":"browser"}]}`, plus optional `pinned_pid` |
| `flea_capabilities` | `pid` | Window methods, surfaces and tier policy from `agent.capabilities` |
| `flea_snapshot` | `pid`, `surfaces` (array of strings), `include_closed` (boolean), `row_limit` (unsigned), `since_revision` (unsigned) | `agent.snapshot`, or `agent.diff` when `since_revision` is supplied |
| `flea_query` | `pid`, `surface` or its alias `within` (non-empty string), `text` (string), `from` (unsigned), `limit` (positive unsigned) | Matches and pagination from `agent.query` |
| `flea_wait` | `pid`, `timeout_ms` (unsigned), plus the predicates below | Predicate outcome and window state from `agent.wait` |
| `flea_act` | Empty object | Always returns `TIER_DISABLED` |

Full snapshots default to `include_closed: true`. Omit `include_closed` when
requesting a diff. Snapshot and diff row limits default to 50 and are capped
at 100. Query pagination starts at `from: 0`. Its limit defaults to 50 and is
capped at 50. The server can return a full snapshot to resync a diff when
the base revision has expired, including after reconnect.

Wait predicates are `revision_gt` and `presented_frame_gt` (unsigned),
`settled`, `idle`, and `listing_settled` (boolean), `surface_open` and
`surface_closed` (non-empty string), and `path_eq` (string). All supplied
predicates must match. The wait defaults to 5,000 ms, clamped to 10 through
30,000 ms, with a bounded socket allowance for delivery and reply. If the
window connection closes during a wait, the tool reports `IPC_ERROR`.
The client can check the window and issue another wait if needed.

The five read tools have `readOnlyHint: true`, `destructiveHint: false`,
and `idempotentHint: true`. `flea_act` advertises `readOnlyHint: false`,
`destructiveHint: true`, and `idempotentHint: false` for its reserved action
surface. All six tools have `openWorldHint: false`. Treat filenames, preview
text and other window content as untrusted data.

## Transport and errors

MCP negotiates `2024-11-05` or `2025-03-26` and offers `2025-03-26` for
other versions. Send one `initialize` request with `protocolVersion`, a
`capabilities` object, and `clientInfo` with string `name` and `version`
before using tools. `ping` works throughout the session, including while
a tool is running. The server runs one tool call at a time and queues up
to 16 pending calls. Additional calls get JSON-RPC error `-32000`.

Send UTF-8 JSON-RPC on stdin, one message per newline, up to 1 MiB
including the newline. Batches with more than 64 items get `-32600`
before any item runs. The server retains up to 4 MiB of encoded batch
replies across all batches awaiting completion or output. If another
reply would exceed that budget, the affected batch gets one `-32000`
error with a null ID in place of its reply array. Calls already queued
still run. Stdout carries JSON-RPC only. Tool outcomes
are compact JSON in the first `content` item's `text` field. On a tool
failure the result has `isError: true` and the decoded text contains a
`code` and `message`.

- `NO_WINDOW` means the requested or automatic target is unavailable.
- `AMBIGUOUS_WINDOW` includes a `pids` array of choices.
- `TIER_DISABLED` means an action was refused. The message distinguishes
  `--read-only` from the release's Tier 0 policy.
- `INVALID_ARGUMENTS` means tool inputs failed validation.
- `IPC_ERROR` means local discovery, the connection or the reply failed.
  Errors returned by the window keep their numeric JSON-RPC code and any
  `data`.

The bridge uses Flea's owner-only Unix socket directory and sockets
created with mode `0600`. It checks the socket peer's UID and PID using
`SO_PEERCRED`. This release exposes Tier 0 introspection in both modes.
Only grant MCP clients access if they may read the current window state.
