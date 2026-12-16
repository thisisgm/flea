# Window IPC

The GPUI window exposes typed IPC targets for the browser (`flea`) and file chooser
(`fleapicker`), preserving signature compatibility with the pre-0.4.0 `0.3.12` surface.
The backend's JSON-lines protocol remains separate.

```bash
flea ipc [--pid N|--id N|--any] call <target> <function> [arguments...]
flea ipc [--pid N|--id N|--any] show
```

## Quick start

Open Flea windows use the window class `com.thisisgm.flea`. To inspect which folder each window
shows on Hyprland, query it by process ID:

```bash
for p in $(hyprctl clients -j | jq -r '.[] | select(.class == "com.thisisgm.flea") | .pid'); do
    echo "$p $(flea ipc --pid "$p" call flea path)"
done
```

To open a folder and wait until a window shows it, run `flea /path/to/folder` and poll
`flea ipc --pid PID call flea path`. Use `flea --actions` and `flea --action <id>` to list and
trigger registered window actions from scripts (see
[Run an action from outside](../PLUGINS.md#run-an-action-from-outside) for `--window <pid>` and
exit codes).

The `ipc` verb owns its arguments, including strings such as `--version` or
`--backend`; they do not dispatch another Flea mode.
Selectors precede `call` or `show`. `--pid` selects exactly that process and never
falls back to another window. With no selector, or with `--any`, the oldest live
browser endpoint is tried first; file choosers (`fleapicker`) are reached only with an
explicit `--pid` (`-i N` or `--id N`, which accept the native instance ID, its PID).
Strings print bare, integers print in decimal, and booleans print `true` or `false`.
A returned string gets one trailing newline, including an empty string. A void
return writes no bytes. `show` prints `target NAME` followed by indented
`function NAME(argument: type): type` lines. Function order is not contractual.

`src/ipc/functions.rs` and `src/ipc/registry.rs` define the complete `flea` and `fleapicker`
signatures (argument names, types, return types, and arities), plus `version(): string` and
`quit(): void` lifecycle functions on both targets. Run `flea ipc show` to inspect the live
registry. Registry tests compare complete signatures against the `0.3.12` compatibility baseline
rather than a hardcoded function count.

Both `flea` (browser, implemented under `crates/flea-gui/src/ipc/`) and `fleapicker` (native file
chooser, implemented in `crates/flea-gui/src/g2/picker_portal/ipc.rs`) run on the shipped GPUI
window. Reads such as `flea.ready`, `flea.path`, `flea.total`, `flea.cursor`,
`flea.selectionCount`, and `flea.selectedIndices` read the committed shell model rather than a
pending listing (`ready` means the shell entity is available, not that a listing has completed).
`flea.version` and `fleapicker.version` return the package version; `flea.quit` and
`fleapicker.quit` stop the addressed process after flushing the void reply.

## Exit statuses and streams

| Status | Meaning | Output |
| --- | --- | --- |
| 0 | Successful call or `show` | The returned bytes on stdout |
| 0 | Unknown target or function | `Target not found.` or `Function not found.` on stdout |
| 0 | Missing call target or function | `Target required to send message.` or `Function required to send message.` on stdout |
| 0 | Wrong arity or unparseable typed argument | Server diagnostic and function definition on stdout |
| 2 | Invalid client syntax or malformed wire request | A diagnostic on stderr |
| 3 | Registered function not ported | `FLEA_IPC_NOT_PORTED target.function` on stderr; stdout is empty |
| 255 | Missing, unavailable, unsafe or unresponsive endpoint | A diagnostic; a missing explicit PID prints `No instance found for pid N` on stdout |

Every diagnostic ends with one newline. A registered refusal is distinct from
lookup failure and a successful empty string. Integer arguments accept signed
32-bit decimal values with surrounding whitespace. Boolean arguments accept
`true`, `false`, `1`, or `0`. Strings are passed without interpretation.

## Socket and wire format

Browser windows bind `$XDG_RUNTIME_DIR/flea-ipc/PID.sock` and file choosers bind
`$XDG_RUNTIME_DIR/flea-ipc/picker-PID.sock`. The runtime directory and
`flea-ipc` directory must be owned by the effective user with no group or other
permissions; the socket is mode 0600 inside a mode 0700 directory. Directory and
socket symlinks are refused. Clean shutdown removes only the socket inode this
process bound. Startup removes a stale socket only if its PID is dead and a
nonblocking connect probe reports refusal, with identity and liveness rechecked.
The probe never waits for queue space. An unrelated file, a live PID, or a
connectable, pending or backlogged socket is retained.

Each connection carries one UTF-8 JSON request line and one JSON reply line:

```json
{"call":["flea","path"]}
{"code":0,"stdout":"/home/user\n","stderr":""}
```

`{"show":true}` requests the registry. JSON escaping preserves spaces, newlines,
quotes, Unicode and empty arguments. Requests are bounded to 64 KiB, replies to
16 MiB on the client. Incomplete, invalid UTF-8 and oversized lines are refused.
The server verifies the connecting peer's UID via `SO_PEERCRED`. One-shot CLI connections accept up
to 32 concurrent clients, bound request reception to two seconds, and apply a two-second reply and
model-response timeout (four seconds for `runAction`). The same socket also multiplexes up to 8
concurrent persistent JSON-RPC 2.0 agent sessions (`crates/flea-gui/src/ipc/server_agent.rs`,
`src/ipc/agent_wire.rs`), each with a 256 KiB request cap, 4 MiB reply cap, and 60-second idle
timeout. The client uses a nonblocking connect with a five-second deadline, then five-second read
and write timeouts. A connection deadline returns status 255 with a timeout diagnostic. Stalled
readers and disconnected clients run on separate workers and cannot block the UI or other calls.

Sockets are bound before the GPUI event loop starts. Registry formatting and all
socket I/O run on workers. Model reads pass through a bounded channel into a GPUI
entity task. The task reads one current model and sends its answer without waiting
for the client to consume it. No filesystem or socket operation runs in that task.

## Harness selection

Shell harnesses source `tools/flea-ipc`, then call `flea_ipc_init "$binary"` once
after choosing the launched binary. `gpui` is the default (`tools/flea-ipc`), and a direct
`flea-gui` launch also selects the native client. A direct `qs` launch explicitly initializes
with `flea_ipc_init qs`. The exported `FLEA_IPC_KIND`, `FLEA_IPC_BIN`, and
`FLEA_IPC_HELPER` keep that decision fixed through subprocesses and timeouts.

Use `flea_ipc_call` for the `qs ipc` grammar, `flea_ipc_drive` for existing
`omarchy-drive ipc` arguments, and `flea_ipc_wait` for existing IPC waits. Commands
under `timeout` or `env` invoke `"$FLEA_IPC_HELPER"` with the same arguments, or
its `drive` and `wait` verbs. QML calls pass through their original clients with
unchanged arguments, streams and status. Native `-p` selectors resolve an exact
configuration to one PID and refuse ambiguous windows. Prefer explicit PIDs.
`flea_ipc_list` supplies the selected frontend's instance list. Native IDs are
decimal PIDs. Python harnesses use `tools/flea_ipc.py`'s `Client` and pass its
`environment()` to subprocesses. The helper never probes a function to guess
which frontend answered.

`tests/gui-ipc.sh` exercises the real CLI and production socket server using the
`flea-gui` `ipc-fixture` example as a headless surface. Its marked private runtime
is mandatory. `tests/run-all.sh` builds the fixture before running the suite.
The same contract runs during `cargo test --locked --workspace`; GPUI tests also
exercise the shell entity's actual executor task. The headless fixture proves
transport and dispatch, while compositor rendering remains a separate check.

## Owned test windows

Window-driving harnesses source `tests/lib/flea-transport.sh`. `tests/native-transport.sh`
defaults `FLEA_TEST_FRONTEND` to `gpui`. Use `flea_test_launch PATH LOG`, `flea_test_call call
TARGET FUNCTION`, and `flea_test_quit` for normal shutdown or `flea_test_stop` for failure
cleanup. Python harnesses use `Client.start_owned(PATH)` or `tests/lib/flea_transport.py`'s
`Window`. The helper chooses binaries only from this worktree's `target/debug` or `target/release`
build, or its explicit `CARGO_TARGET_DIR`. It never finds a Flea binary on PATH.

Each launch gets a marked `mktemp` root, a private runtime and a dedicated process
group. A supervisor holds the launch directory open, providing a short runtime path
through `/proc/PID/fd/N/runtime` so Unix sockets fit even in long worktree paths. Calls
validate the launched PID's start time, environment marker, group and socket inode,
then verify the connected peer's PID. A failed or incomplete read cannot become
a successful empty reply. `Window.quit()` checks the native acknowledgment before
waiting for group drain. Native status 3 preserves `FLEA_IPC_NOT_PORTED` verbatim for any
registered signature that is not supported on a given target.

Set `FLEA_TEST_WINDOWS_ROOT` to a private marked root to own several windows.
The existing IPC helper, PID lookup and instance listing then resolve only those
windows. Ambiguous configuration selectors and foreign PIDs fail. Cleanup signals
only verified members of a launched process group, waits for backend drain, and
keeps evidence roots. Unowned QML client forwarding keeps its existing arguments, streams and statuses.
`tests/native-transport.sh` covers controls and default GPUI launches (delegating headless runs to
`tests/native-transport-gpui.sh`, with opt-in `FLEA_TEST_FRONTEND=qml`);
`tests/native-transport-gpui.sh` covers the shipped native window where a compositor or Xvfb is
available.

Cleanup uses one bounded TERM/KILL drain, including failed startup. The supervisor
acts as a subreaper and retains the launch leader until its owned descendants have
exited and been reaped. Historical startup diagnostics remain available after a
successful cleanup retry. Native quit waits for natural exit and a zero process
status; cleanup that required a signal cannot satisfy its acknowledgment.
QML listings retain Quickshell's complete instance metadata and original instance
IDs. An ID selector resolves that metadata to an owned PID before forwarding.
The Xvfb launcher records start time and group and signals through a pidfd only
after checking the same identity. The transport suites run with no controlling
tty, a private PID namespace, and an explicit environment built with `env -i`.
