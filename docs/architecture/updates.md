## Updates

The updater in `src/update/` chooses an update source from the installation and the
selected channel. A fresh install follows its build channel. `flea --channel stable`
and `flea --channel nightly` save an explicit preference in `ui.json` without
contacting an update source. `flea --update check --channel <channel>` overrides
the preference for one check. See the [CLI contract](../cli-contract.md) for output
fields and exit statuses.

### Install detection and checks

The CLI queries `pacman -Qqo` for the running executable's resolved path, then
reads `pacman -Qi` under the C locale for the installed version and validation type.
A signed `flea` package is OPR (`opr`). The dedicated `flea-nightly` package is
`pacman_nightly`, `flea-bin` is `release`, and other package owners are `local`.
For an ownerless executable, the updater validates the managed layout
`versions/<version>/bin/flea`, the install marker, and the `current` link in an
owner-controlled directory. A matching installation is `standalone`. An unmanaged
binary is `unowned`. Release, local, and unowned builds report `unchecked` and make
no network requests.

- **OPR Stable.** `checkupdates` compares against the repository pacman will use.
  It refreshes a private copy of the sync databases and needs no root access.
- **Nightly packages.** A channel-specific release feed names the architecture's
  package and its SHA-256 digest. The updater can read the named release checksum
  for older feeds that lack a package entry. A package switch back to Stable
  queries pacman's repository for the OPR version.
- **Standalone.** The selected channel's feed supplies the architecture's bundle
  and SHA-256 digest. The feed's channel, version, tag, and artifact names are
  validated before an offer is shown.

Nightly versions compare by base version and date, then by run number where both
builds are numbered. A numbered run supersedes a commit-stamped build on the same
date. A stamp of seven hexadecimal digits always identifies a commit, including
stamps made entirely of decimal digits. Runs use one to six decimal digits
without leading zeros (1 through 999999). For distinct commits on the same
date, the feed selects the offered build. For an identical package build, a
higher package revision is an update.

### Apply and relaunch

`flea --update` uses the selected channel. OPR Stable upgrades launch Omarchy's
fixed `omarchy-launch-floating-terminal-with-presentation omarchy-update` command.
Omarchy handles the system update, authorization, and its usual snapshot and pacman
checks.

For a direct update, Flea streams the asset into a private cache directory and
verifies its SHA-256 against the release metadata. It reopens and verifies the
stored file before installation. Nightly package updates use pacman `-U` with the
verified file. A managed package switch back to Stable uses pacman `-S` for OPR's
`flea`. Package authorization goes through polkit, with a terminal fallback when
unavailable. Pacman owns all system package writes and applies its configured
package validation policy. SHA-256 checks the asset against the published digest.
For a detached package install, Flea holds a shared lock through terminal startup.
The terminal takes its own lock before starting sudo and removes the cached
package after the command returns, including on cancellation. If readiness has
not arrived after ten seconds, Flea reports a retryable error. Check for a late
terminal before retrying. A later download reclaims abandoned marked directories
containing a Nightly package or standalone bundle when it can lock them
exclusively. Marked directories from installers predating the lock protocol
are only reclaimed when both the directory and marker predate the current boot.

Standalone activation takes the same installation-directory lock as the installer.
While holding that lock, it reclaims abandoned marked unpack stages that it can
lock exclusively. It checks the archive paths and entry types, stages the bundle
under the install root, validates the launcher, helpers and assets, and smoke-tests the staged
launcher's `--version`. If an existing `versions/<version>` has a `META` marker
matching `sha256=<digest>`, Flea revalidates and smoke-tests that directory in
place without unpacking the archive again. It rechecks the selected channel
before publishing the version directory and atomically renaming the new
`current` link over the old one.
The previous version remains available and a failed activation leaves `current`
pointing to it. A switch to Stable backs up settings when the target's state version
requires it. `flea --update relaunch` starts the active standalone version in a
detached process.

### Settings and tests

The GPUI About panel and background menu render updater results from the CLI.
The About provenance probe uses the same managed-layout check as the CLI, so a
standalone install keeps its Update Flea action. The automatic setting governs the
About check and background polls. Manual checks still work with automatic checks
disabled.

The updater tests cover version order, feed validation, SHA-256, package handoff,
and standalone activation and failure paths. `tests/update.sh` exercises the built
CLI with scripted package tools and a detached presenter. Settings tests cover
About update actions and version labels.

---

Navigation: [architecture index](README.md),
[load-bearing rules](../../AGENTS.md#the-seven-load-bearing-rules).
Source paths in this reference are relative to the repository root.
