# Flea threat model

## What Flea is

Flea is a keyboard-first file manager for Linux, with a GUI, a terminal interface and an optional AirDrop
service. It runs as the logged-in user. Only `flea-airdropd` runs as root, with `CAP_NET_ADMIN` and
`CAP_NET_RAW`. The asset to protect is the user's account: their files, their credentials and code
execution as them.

| Component | Path | Role |
| --- | --- | --- |
| `flea` | `src/` | Launcher, CLI, TUI (`src/tui/`) and `flea --backend`, which does every listing, file operation, archive job, search and thumbnail |
| `flea-gui` | `crates/flea-gui/` | GPUI desktop window, Quick Look, the file chooser window, media and preview workers |
| `flea-airdrop`, `flea-airdropd` | `crates/flea-airdrop/` | AirDrop send and receive (user process) and the radio daemon (root, system D-Bus) |
| Helpers | `tools/` | Installed helpers: `flea-portal`, `flea-filemanager1`, `flea-udisks`, `flea-mpris` (Python) and `flea-gio-auth` (Expect) |
| Legacy QML | `ui/`, `shelf/` | The pre-0.4.0 frontend. It is no longer launched as the window, but the figure and HTML helpers and the Omarchy shelf still load parts of it |

GPUI itself is a pinned git dependency. Report a flaw there only when Flea's own use of it is reachable
from the inputs below.

## Where untrusted input enters

Assume the attacker controls the bytes, names and layout of any file or folder the user downloads,
unpacks, mounts or receives, and any peer on the local network or in radio range. The user only has to
browse, select, preview, extract or receive. No confirmation of danger is implied by those actions.

1. **Names and directory layout.** Linux names hold any byte except `/` and NUL: newlines, control and
   escape sequences, bidi overrides, leading dashes, invalid UTF-8. They reach argv, URIs, the JSON-lines
   protocol, `.trashinfo` records, the terminal and drag or clipboard payloads. See `src/bytename.rs`,
   `src/rawname.rs`, `src/json.rs`, `src/backend/protoparse.rs`, `src/tui/`, `src/clip/`.
2. **Races on file operations.** Another user or process may swap a path for a symlink or hard link
   during copy, move, merge, trash, restore, delete, chmod, rename, undo or open, especially in shared
   folders such as `/tmp` or on removable and network drives. See `src/backend/copy*.rs`, `merge*.rs`,
   `trash*`, `menudelete.rs`, `permissions*`, `undo*.rs`, `src/open.rs`, `src/runfile.rs`.
3. **Archives.** tar, zip, 7z, zst and others are listed, extracted, created and converted by `bsdtar`
   and `7z` inside a bubblewrap jail, into a private staging folder that is then renamed into place.
   Relevant classes: `..` and absolute members, writes through archived symlinks or hard links,
   collisions, special files and decompression bombs. See `src/backend/archive*.rs`, `extract*.rs`.
4. **Previews and thumbnails.** Selecting a file is enough to decode it: images, SVG, HEIF, TIFF, RAW, PDF,
   Office, fonts, DXF, 3D models, audio, video, HTML, Markdown, CSV and archives. See `src/dxf/`,
   `src/inflate/`, `src/backend/imgthumb/`, `src/backend/raw*.rs`, `src/backend/model3d*`,
   `src/backend/thumb*.rs`, `crates/flea-gui/src/g2/{doc_preview,media_preview,model_preview,quick_look_overlay}/`.
5. **AirDrop.** Unauthenticated radio and network peers reach the AWDL frame and TLV parsers, mDNS, BLE,
   HTTP, plist, CPIO, gzip and DVZip decoders before or after TLS. See `crates/flea-airdrop/src/awdl/`,
   `src/proto/`, `src/net/`, `src/identity/` in that crate. The root daemon also parses radiotap, netlink
   and driver replies (`src/radio/`) and serves the system bus (`src/daemon/`, polkit gated).
6. **Remote file systems and services.** SMB, SFTP, FTPS, WebDAV, NFS, MTP and cloud mounts through GVFS,
   the kernel or rclone may return hostile names, sizes and metadata. LocalSend and Taildrop discovery
   replies are untrusted. See `src/backend/{netfs,gvfs*,rclone*,localsend*,nearby*,mtp*}.rs`,
   `crates/flea-gui/src/g2/network_shares/`.
7. **Local IPC.** The FileChooser portal takes requests from sandboxed applications (`tools/flea-portal`,
   `crates/flea-gui/src/g2/picker_portal/`), `FileManager1` takes D-Bus calls, and window sockets live at
   `$XDG_RUNTIME_DIR/flea-ipc/` (`src/ipc/`, directory 0700, socket 0600). `flea mcp` (`src/mcp/`) must
   stay read-only.
8. **Desktop files, settings and plugins.** `.desktop` and `.thumbnailer` entries, MIME data, git metadata
   in a browsed folder, `ui.json`, `keys.toml` and plugin manifests or replies
   (`src/plugin_runtime/`, `src/backend/plugin*.rs`). An installed plugin or a script the user put in
   `$XDG_CONFIG_HOME/flea/scripts` is trusted code. What it is handed from an untrusted folder is not.
9. **Updates and disk images.** The release feed, downloads and SHA-256 checks (`src/update/`,
   `packaging/install.sh`), and the image flasher, which must never write to a disk the user did not choose
   (`src/backend/flash*.rs`, `tools/flea-udisks`).

## Security boundaries that must hold

- **Decoder sandbox.** Backend child decoders and archive tools run under `prlimit` and `bwrap`: no network,
  a cleared environment, and no writable host path except the job's output; if either tool is missing the
  job must fail, never run unconfined. See `src/backend/sandbox.rs`, `src/backend/sandbox_programs.rs`,
  `src/backend/jail.rs`, `src/backend/htmlsandbox.rs`, `src/backend/pluginpreview_sandbox.rs`. The GUI media
  preview process launches its helper directly inside `bwrap` (without `prlimit`) and must likewise fail
  closed when `bwrap` is unavailable. See `crates/flea-gui/src/g2/media_preview/sandbox.rs`.
- **Forked worker jail.** Warm thumbnail and preview workers fork one child per file with Landlock write
  denial, seccomp and rlimits, and answer over passed descriptors. See `src/forkjail*.rs`, `src/fdpass.rs`,
  `src/backend/thumbworker.rs`, `crates/flea-gui/src/g2/quick_look_overlay/jail/`. Whatever a jailed child
  sends back is untrusted to the parent.
- **Extraction and reception stay in place.** Nothing is written outside the chosen destination, and nothing
  existing is overwritten without the user's choice.
- **Nothing runs silently.** Opening an executable asks first and rechecks the file's identity before
  starting it. Children are started from argv, not from a shell string built out of file names.
- **AirDrop asks.** A peer cannot place a file without the user accepting that transfer. Only root or a
  polkit-authorized caller can control the radio.

## How to exercise it

The scan image is built with debug assertions, line tables and frame pointers. Everything works offline.

- Binaries: `/src/target/debug/flea`, `flea-gui`, `flea-airdrop`, `flea-airdropd`. `cargo test`
  prints the path of each test binary under `/src/target/debug/build/`.
- Shared library tests: `cargo test --locked --lib`. AirDrop tests: `cargo test --locked -p flea-airdrop`.
- Backend and TUI unit tests live in the binary, not the library: `cargo test --locked --bin flea <filter>`, for
  example with `backend::archive`. Always give a filter: without user namespaces the full run aborts partway.
- GUI unit tests, headless: `cargo test --locked --workspace --lib <filter>`. Keep `--workspace`, which reuses the
  prebuilt GUI artifacts. `-p flea-gui` rebuilds them.
- The backend needs no display. It reads one JSON request per line on stdin and replies on stdout:
  `printf '{"c":"list","path":"/tmp","first":50}\n' | target/debug/flea --backend`. The protocol is in
  `docs/protocol.md`.
- Shell suites in `tests/`, such as `tests/archive.sh`, `tests/archive-threat.sh` and `tests/sandbox.sh`, drive
  the debug binary. Some need tools or a desktop session that the image lacks.
- Sandboxed paths need user namespaces and a mountable `/proc`. Where the container denies either, `bwrap` fails
  and those jobs and tests fail closed. That is the environment, not a finding. Compare a failing test with an
  unmodified checkout before you report it.
- Cargo starts tests and binaries through `setpriv`, which drops root's file permission overrides. A binary started
  directly keeps them, so use `cargo run` or the same `setpriv` prefix to judge a permission check.
- Design notes: `docs/architecture/thumbnail-sandbox.md`, `preview-worker.md`, `thumbnail-worker.md`,
  `write-operations-and-the-undo-journal.md` and `the-image-flasher.md` in the same folder.

## How we rate severity

Rate the demonstrated impact with the fewest user actions needed. Say so when a step is unproven.

- **Critical:** code execution as the user, or as root, from browsing, previewing, thumbnailing, extracting
  or AirDrop reception. Escape from the `bwrap` or forked-worker sandbox to the host.
- **High:** creating, overwriting or deleting files outside the target folder. Privilege escalation,
  including through `flea-airdropd` or the disk helper. Bypassing AirDrop consent, polkit or the run
  confirmation. Memory corruption or undefined behavior in an `unsafe` block reachable from untrusted
  input. Code execution confined to an intact sandbox also belongs here, not in Critical.
- **Medium:** a crash, hang or resource exhaustion that hostile content or a remote peer triggers and that
  takes down the window, the backend or the daemon. Path or name spoofing that misleads the user about what
  they act on. Disclosure of file contents, passwords or paths to another user or peer.
- **Low:** a failure contained to one preview or one job, or a hardening gap with no demonstrated impact.

## Out of scope

- The user deliberately running a program or script, or installing a plugin, that they chose to trust.
- Attacks that already need code execution as the same user, or write access to the user's own Flea
  configuration, including denial of service that way.
- Panics, `unwrap` calls and `unsafe` in test-only code, benches, fixtures, `examples/` and developer
  scripts in `tools/` that are not installed.
- Bugs in third-party tools (`bsdtar`, `7z`, `ffmpeg`, LibreOffice, GVFS) that the sandbox contains. Report
  them when Flea's use of the tool makes the impact cross a boundary above.
- A decoder that hits its CPU, memory or time limit and fails with an error. That is the design.
