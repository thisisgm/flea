# Installing Flea

Flea ships through four install routes on Linux (`x86_64` and `aarch64`): the standalone installer
script (Arch, Debian, Fedora, openSUSE, Ubuntu, and other Linux distros), the Omarchy Package
Repository, `mise`, and the NixOS flake. Source builds also run on any Wayland or X11 Linux
desktop.

Per-user preferences live outside the package and are managed by four flags: `flea --default` makes
Flea your default file manager, puts it in front of other file managers for "Show in folder",
routes the desktop's file chooser to it, and writes udiskie's encrypted-drive rule;
`flea --default --no-udiskie` leaves the encrypted-drive rule alone; `flea --udiskie` manages that
rule on its own; `flea --picker` switches the file chooser alone; `flea --icons` switches the
theme-matched Omarchy icons alone. All are described below.

## Standalone Linux installer

Install the latest SHA-256-verified release tarball, desktop entries, icons, and portal files into
`~/.local` (or a custom `--prefix`) on FHS `x86_64` or `aarch64` Linux distros (on NixOS, use the
flake below instead; `install.sh` refuses NixOS when no usable FHS dynamic loader is present
unless `FLEA_INSTALL_ALLOW_NIXOS=1` is set):

```bash
curl -fsSL https://raw.githubusercontent.com/thisisgm/flea/main/packaging/install.sh | bash
```

Pass `--nightly` to track nightly builds, or `--uninstall` to remove a standalone install after
running `flea --default off`:

```bash
curl -fsSL https://raw.githubusercontent.com/thisisgm/flea/main/packaging/install.sh | bash -s -- --nightly
curl -fsSL https://raw.githubusercontent.com/thisisgm/flea/main/packaging/install.sh | bash -s -- --uninstall
```

Standalone installs check and apply verified updates through `flea --update` or Settings > About.

## Omarchy Package Repository

On Omarchy, Flea installs as a standard Arch package from the Omarchy Package Repository (`flea`)
with no `.INSTALL` scriptlet, so pacman owns every packaged file on install and removal. `omarchy`
is an optional dependency (`optdepends`), and Flea is published through OPR rather than the AUR.

```bash
omarchy pkg add flea
```

Omarchy's build host builds and signs each tagged release for x86_64 and aarch64, so nothing
compiles on your machine. `omarchy update` keeps it current: a release arrives a day or more after
it ships, once Omarchy has reviewed and built it. Omarchy refuses `yay -Syu` and `pacman -Syu`;
`omarchy update` is the update command.

**Moving from the AUR.** Earlier releases were also on the AUR as `flea-bin`, `flea-git` and a
source-built `flea`. To move from `flea-bin` or `flea-git`, run the interactive command and answer
`y` when pacman asks whether to remove the AUR package:

```bash
sudo pacman -S flea
```

`omarchy pkg add flea` cannot make that swap: it passes `--noconfirm`, pacman then answers its own
removal question with the default No, and the install stops at "unresolvable package conflicts".
`PKGBUILD` declares `conflicts` and `replaces` for `flea-bin` and `flea-git`: `omarchy update`
moves them onto `flea` at the next sync, and an interactive `sudo pacman -S flea` swaps them now.
The AUR's `flea` shares the repository package's name, so `omarchy update` replaces it at the next
release. `flea --default` and `flea --picker` write per-user files, so the move keeps them.

`mutt` also ships `/usr/bin/flea`, so the package conflicts with it; remove `mutt` (or switch to
`neomutt`) first, or run `sudo pacman -S flea` and answer `y`.

## mise

Install the prebuilt `flea` and `flea-gui` binaries directly through [mise](https://mise.jdx.dev):

```bash
mise use -g github:thisisgm/flea
```

The `mise` route installs binaries only and does not install desktop entries, icons, or the XDG
portal file chooser.

## NixOS

Install or run Flea on NixOS using the tracked flake at the repository root:

```bash
nix run github:thisisgm/flea
```

On NixOS system configurations, add `inputs.flea.packages.<system>.default` to
`environment.systemPackages` (or apply `inputs.flea.overlays.default` and install `pkgs.flea`).

In Home Manager, import `inputs.flea.homeManagerModules.default` to configure `programs.flea`
declaratively:

```nix
{
  programs.flea = {
    enable = true;
    portalEnable = false;
    fileManager1Enable = false;
  };
}
```

The Home Manager module defaults to a package without pre-installed portal or `FileManager1`
registrations so `portalEnable` and `fileManager1Enable` control those D-Bus and portal files
declaratively across store upgrades (prefer those options over `flea --default` on Home Manager).
The flake pins the exact Rust toolchain from `rust-toolchain.toml` via `oxalica/rust-overlay`,
sets ELF `RUNPATH` on `flea` and `flea-gui` for sandboxed runtime libraries without exporting
`LD_LIBRARY_PATH` to launched apps, and rewrites desktop and D-Bus `Exec=` paths into the Nix store.

## Dependencies

[PKGBUILD](../PKGBUILD) is the authoritative package list (`depends`, `makedepends`, and
`optdepends`). The main categories are:

- **Build (`makedepends`):** `cargo` (Rust 1.100.1+, [rust-toolchain.toml](../rust-toolchain.toml)
  pins 1.100.1), `git` (fetches the pinned GPUI fork during `prepare()`), and `pkgconf`.
- **Runtime (`depends`):** C/C++ runtime (`glibc`, `gcc-libs`), Wayland/X11 and GPU
  libraries (`wayland`, `libxcb`, `libxkbcommon`, `libxkbcommon-x11`, `fontconfig`, `glib2`,
  `libglvnd`, `vulkan-icd-loader`, `vulkan-driver`), preview and search tools (`bat`, `jq`, `libheif`,
  `libjpeg-turbo`, `mpv`, `poppler-glib`, `quickjs-ng`, `ripgrep`, plus `qt6-declarative` and
  `qt6-webengine` for the HTML preview helper until a native renderer replaces it), and
  desktop/sandboxing/storage helpers (`bubblewrap`, `expect`, `gvfs*`, `hicolor-icon-theme`,
  `python`, `python-gobject`, `shared-mime-info`, `udisks2`, `usbmuxd`, `util-linux`,
  `wl-clipboard`, `xdg-terminal-exec`, `xdg-utils`).
- **Optional (`optdepends`):** `7zip`, `bluez`, `dropbox-cli`, `ffmpeg`, `ffmpegthumbnailer`, `imagemagick`,
  `hostapd`, `libarchive`, `libnotify`, `libreoffice`, `omarchy`, `openssl`, `tailscale`, `vulkan-swrast`, and `zoxide`. LocalSend sending
  also needs `localsend-cli` on `PATH` (it is not an `optdepends` entry).

Native font previews use Bubblewrap's `--ro-bind-fd` support (0.10 or a distributor backport)
to mount the selected font read-only. ImageMagick handles files over 64 MiB and can recover
when the native worker fails.

On non-Arch distributions, install the matching development packages (`-dev` / `-devel`) for the
linked C, Wayland, X11, and graphics libraries listed in `PKGBUILD` (on Debian and Ubuntu, read the
`install-deps` case of [packaging/flea-release-build](../packaging/flea-release-build) for the `apt`
package list; running it invokes `sudo apt-get install` and also installs CI fonts and a private
ImageMagick build).

## Build and install

```bash
git clone https://github.com/thisisgm/flea.git
cd flea
mkdir -p ../flea-build
cp PKGBUILD ../flea-build/
pkgver=$(. ./PKGBUILD && echo "$pkgver")
git archive --prefix="flea-$pkgver/" -o "../flea-build/flea-v$pkgver.tar.gz" HEAD
(cd ../flea-build && makepkg -fCsi --skipchecksums)
```

The repository's `PKGBUILD` is the Omarchy Package Repository's recipe, the same text apart from the
release fields, so a local build is the build the repository makes. Its `source` is the release
tarball. `git archive` writes that tarball from the checkout under the same name into `flea-build`,
and makepkg uses a source file it finds beside the `PKGBUILD` instead of downloading one. The build
runs there and not in the clone because makepkg unpacks into a `src/` beside the `PKGBUILD`, and the
clone's `src/` is Flea's own code. `-f` builds again when the version has not changed, where makepkg
would otherwise install the package it already has, and `-C` empties the previous build's `src/`
first, so a file deleted since then is not packaged. `--skipchecksums` is needed because the
recipe's checksum is a placeholder that only a release replaces; the tarball is your own commit, so
git already vouches for it. `-s` pulls in anything missing from `depends`, `makedepends`, and
`checkdepends`, and `-i` hands the finished package to pacman. `check()` runs the test suites, so a
package that builds is a package whose suites passed. **The last commit is the source:**
`git archive` packages `HEAD`, so commit an edit before you build it.

## AirDrop

Enable AirDrop in Settings > Plugins. The Wi-Fi adapter row shows the result of
`flea-airdrop doctor --json`. Everyone mode can receive for ten minutes. Contacts Only
requires a configured Apple identity and OpenSSL to verify Apple records. BlueZ provides
Bluetooth wake-up when available.

The Arch package installs the `com.thisisgm.flea.AirDrop` system D-Bus service and PolicyKit
policy. The service starts on demand. On NixOS, import `inputs.flea.nixosModules.airdrop`
to register it and configure NetworkManager, systemd networking, and the firewall.
With a firewall managed through firewalld or ufw, allow TCP 8770 and UDP 5353 on
`awdl0` for incoming transfers and discovery.

The standalone installer ships the CLI, daemon and service files in each installed version.
Native `awdl0` can work without the service. For other adapters, install the system files
from a verified, unpacked release tarball with `sudo make BINARY_DIR=. install-airdrop`.
Run the same command from the matching tarball after each standalone update.
This installs root-owned files under `/usr`, including the daemon at
`/usr/lib/flea/flea-airdropd`. Reload systemd with `sudo systemctl daemon-reload` after install.
On Debian, Ubuntu, Fedora and openSUSE, package managers can own these files instead. Build a
Debian package with `packaging/flea-deb RELEASE_DIR VERSION ARCH OUT_DIR`, or use
`packaging/flea.spec` with the matching native release tarball in the RPM sources directory
and `rpmbuild -bb --define 'flea_version VERSION' packaging/flea.spec`.

## What lands on disk

| Path | What it is |
|---|---|
| `/usr/bin/flea` | CLI, backend (`--backend`), TUI (`--tui`), and GUI launcher |
| `/usr/bin/flea-gui` | native GPUI window and file chooser binary |
| `/usr/bin/flea-airdrop` | unprivileged AirDrop CLI |
| `/usr/lib/flea/flea-airdropd` | system D-Bus radio daemon |
| `/usr/lib/flea/flea-portal` | XDG portal backend (`org.freedesktop.impl.portal.FileChooser`) |
| `/usr/lib/flea/flea-filemanager1` | D-Bus service (`org.freedesktop.FileManager1`, "Show in folder") |
| `/usr/lib/flea/flea-gio-auth` | mount helper answering one GIO mount password prompt |
| `/usr/lib/flea/flea-udisks` | volume and disk-image flasher helper |
| `/usr/lib/flea/flea-mpris` | MPRIS media control helper for Quick Look playback |
| `/usr/share/dbus-1/services/com.thisisgm.flea.FileManager1.service` | D-Bus activation for `flea-filemanager1` |
| `/usr/share/xdg-desktop-portal/portals/flea.portal` | portal backend registration for `xdg-desktop-portal` |
| `/usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service` | D-Bus activation for `flea-portal` |
| `/usr/share/applications/com.thisisgm.flea.desktop` | desktop entry |
| `/usr/share/icons/hicolor/scalable/apps/com.thisisgm.flea.svg` | application icon |
| `/usr/share/icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg` | titlebar logo icon |
| `/usr/share/flea/i18n/<code>/flea.json` | translation catalogs read by `src/i18n/mod.rs` |
| `/usr/share/flea/shelf/` | Omarchy bar shelf plugin assets copied when the shelf is enabled |
| `/usr/share/flea/ui/vendor/` | live QuickJS Markdown math and Mermaid figure bundles and their license notices |
| other files under `/usr/share/flea/ui/` and four symlinks into `/usr/share/omarchy/shell/` (`ui/Commons`, `ui/Ui`, `ui/boot/Commons`, `ui/boot/Ui`) | retained legacy QML/JS assets kept until legacy QML removal completes (the QML frontend itself cannot launch) |
| `/usr/share/libalpm/hooks/flea.hook` | removal note printing the per-user undo commands |
| `/usr/share/licenses/flea/LICENSE`, `/usr/share/licenses/flea/THIRD-PARTY-LICENSES.txt` | MIT license and third-party dependency licenses |

The installed file count is read directly from the built archive rather than pinned here.
`packaging/flea-package-test` verifies that the installed fake root holds that exact count.

## An iPhone's tethering connection

Pairing an iPhone also switches it to its tethering USB configuration, so iOS shows Personal Hotspot
as active while it is plugged in; Flea does not use that connection. To keep this machine from routing
through the phone, tell NetworkManager, which Omarchy runs, to leave that interface alone, for example in
`/etc/NetworkManager/conf.d/90-ipheth-unmanaged.conf`:

```ini
[keyfile]
unmanaged-devices=driver:ipheth
```

Then run `sudo systemctl restart NetworkManager`.

## A GPU without a Vulkan driver

The window draws with Vulkan and falls back to OpenGL. A GPU with no Vulkan driver and an
OpenGL driver without storage buffers, such as Intel HD Graphics 2000 and 3000 (Sandy Bridge),
can use neither, so it needs Mesa's software Vulkan driver, the optional dependency
`vulkan-swrast`:

```bash
omarchy pkg add vulkan-swrast
```

The window then draws on the CPU. Without a usable driver, `flea --gui` exits with status 1 and
says why on stderr and in the journal, and in a desktop notification when it was not started from
a terminal. `flea --tui` in a terminal works on any GPU. [The renderer fallback](gui-renderer.md)
gives the order Flea tries drivers in.

## Make Flea the default

Installing registers Flea for `inode/directory`, `x-scheme-handler/trash`, and
`org.freedesktop.FileManager1`; it makes Flea the answer for none of them, because another file
manager is registered, and it does not touch Omarchy's file-manager keys. All of those are per-user
preferences, so pacman cannot own them, and
Omarchy's own `default` verbs (`omarchy default browser`, `editor`, `terminal`) set exactly this
kind of thing without a package's help. There is no `omarchy default filemanager`, and
`/usr/share/omarchy/` is the package's to overwrite, so Flea carries the verb itself:

```bash
flea --default
```

It does every step below, each reported on its own line, and it is honest about state: run it twice
and the second run says every step it ran is already Flea's and rewrites nothing. It needs no root,
because every file it writes is yours, and it takes no program name, because Omarchy's `default`
verbs take a program name and here the program is Flea. Bare `flea --default` runs all seven steps;
`flea --default --no-udiskie` leaves step 4's udiskie rule alone; `flea --default off` undoes both
halves and `flea --default off --no-udiskie` leaves the udiskie rule as it is. The udiskie step alone
is `flea --udiskie` and `flea --udiskie off`. The files a bare `flea --default` writes are
`~/.config/mimeapps.list`, `~/.local/share/dbus-1/services/org.freedesktop.FileManager1.service`,
`~/.config/hypr/bindings.lua`, `~/.config/udiskie/config.yml` and
`~/.config/xdg-desktop-portal/hyprland-portals.conf` on Omarchy 4.6 (otherwise `portals.conf`
when there is no desktop-specific file). On Omarchy 4.6, Flea uses `omarchy-dock` to swap the file
manager pin, writes themeable icon overlay templates under `~/.config/omarchy/icons/` and refreshes
them with `omarchy-theme-set-icons`, and saves undo records under `$XDG_STATE_HOME/flea/`.

1. **The `inode/directory` and `x-scheme-handler/trash` handlers.** Flea stages `xdg-mime default
   com.thisisgm.flea.desktop inode/directory` and `xdg-mime default com.thisisgm.flea.desktop
   x-scheme-handler/trash` privately, validates the staged result, and publishes the updated
   `~/.config/mimeapps.list` via version-checked atomic replacement when present and atomic
   temp-file publication (`hard_link` or Linux `RENAME_NOREPLACE`, falling back to exclusive direct
   creation via `O_CREAT|O_EXCL`, which prevents overwrites without atomic rename, only when
   neither operation is supported) without clobbering a concurrently created file when absent.
   Version-checked replacement and rollback unlink detect observed concurrent edits before the
   rename or unlink syscall on a best-effort basis; POSIX does not provide an atomic
   compare-and-rename or compare-and-unlink syscall against uncoordinated external editors writing
   in the final check-to-syscall window.
   Each line printed names the previous handler, `folio.desktop` on stock Omarchy 4.6, which comes
   from `/usr/share/omarchy/default/applications/mimeapps.list`. Only folders and `trash:///` URIs:
   a file manager that takes image or archive types is a bad citizen. Each answer is read back with
   `xdg-mime query default` rather than trusted, because `xdg-mime default` exits 0 whatever it
   wrote. If a desktop-specific file such as `~/.config/hyprland-mimeapps.list` overrides either
   handler, the error names that file.
2. **"Show in folder".** Chromium, Firefox, Steam and everything else that reveals a downloaded
   file call `org.freedesktop.FileManager1` on the session bus. Installing Flea registers for that
   name in `/usr/share/dbus-1/services`, as do Folio, Nautilus, Dolphin, Thunar and Nemo.
   D-Bus keeps whichever registration it reads first. Omarchy 4.6 ships Folio,
   so a stock install always has a second claimant,
   and which one wins inside a directory is the bus's business: dbus-broker sorts it, dbus-daemon
   takes it in readdir order, and neither can be steered by installing a package. So this step
   writes one more registration, in the directory that is read before every system one:

   ```text
   ~/.local/share/dbus-1/services/org.freedesktop.FileManager1.service
   ```

   ```ini
   # Written by `flea --default`; `flea --default off` removes it.
   [D-BUS Service]
   Name=org.freedesktop.FileManager1
   Exec=/usr/lib/flea/flea-filemanager1
   ```

   The first line is there because a user-level service file with no provenance is a bug nobody can
   trace; `dbus-broker` and `dbus-daemon` both accept it. The `Exec` is copied
   out of the registration the package installed rather than written down by the command, so a system
   with no `com.thisisgm.flea.FileManager1.service` installed has nothing to put in front and this
   step skips the write. When a session bus is available, Flea asks it to reload its configuration
   on claim, including repeat claims, and after removing the registration. If the reload fails,
   the command reports how to retry it and keeps the registration change.

3. **Omarchy's two file-manager keys.** `SUPER + SHIFT + F` and `SUPER + ALT + SHIFT + F` are bound
   to Folio in Omarchy 4.6 through the `files` and `files-cwd` launchers, in
   `/usr/share/omarchy/default/hypr/bindings/applications.lua`, which
   `omarchy update` overwrites, so the override goes where the Omarchy manual says an override
   goes: appended to `~/.config/hypr/bindings.lua`, between two marker lines, through the manual's
   own `o.rebind`, which replaces a default binding in place:

   ```lua
   -- flea --default: begin. Written by `flea --default`; `flea --default off` removes the block whole.
   do
     local rebind = o.rebind or function(keys, ...) hl.unbind(keys) o.bind(keys, ...) end
     rebind("SUPER + SHIFT + F", "File manager", { launch = 'flea --gui' })
     rebind("SUPER + ALT + SHIFT + F", "File manager (cwd)", { launch = 'flea --gui "$(omarchy-cmd-terminal-cwd)"' })
   end
   -- flea --default: end.
   ```

   Omarchy added `o.rebind` in 4.5. On 4.0 the block takes the two steps `o.rebind` stands for,
   `hl.unbind` then `o.bind`, so the same block loads on both. A block an earlier Flea wrote in the
   `hl.unbind` then `o.bind` shape is replaced where it stands by the next `flea --default`, so
   lines you added after it keep their order, and `flea --default off` removes either shape.

   The cwd key keeps its meaning: `omarchy-cmd-terminal-cwd` is the helper Omarchy's own Folio
   binding reads the active terminal's directory with, and Flea's positional argument is a path.
   After writing, `hyprctl reload` runs and `hyprctl configerrors` is read; if the config no longer
   loads, the file is put back as it was and the command fails saying what `configerrors` said. The
   output names what each key ran before, read off `hyprctl binds`. From outside the session,
   where `hyprctl` cannot be reached, the block is still written and the output says to run
   `hyprctl reload` yourself.

4. **udiskie's passphrase prompt (with `--default`).** Omarchy's `autostart.lua` starts
   `udiskie --automount`, which opens its own GTK passphrase dialog, titled `udiskie`, the moment an
   encrypted drive is plugged in, before Flea is asked anything. The step writes udiskie's user
   config:

   ```yaml
   # Written by `flea --default`; `flea --default off` removes it.
   # Flea asks for the passphrase itself, so udiskie no longer prompts for a locked drive; it still mounts what is unlocked.
   device_config:
   - is_crypto: true
     is_unlocked: false
     automount: false
   ```

   The rule matches only a locked container, so udiskie leaves an inserted encrypted drive for Flea's
   own Unlock and still mounts every plain drive. Once the container is unlocked, by Flea or by
   anything else, udiskie walks from the new cleartext device up to that container, which no longer
   matches, so it mounts the cleartext as before. udiskie reads its config once, at startup, so the
   step then runs Omarchy's own `omarchy-restart-app udiskie` with the arguments the running
   udiskie was started with, and waits up to 5 seconds for it to come back; a udiskie that does not
   come back fails the step, and the line names the command that starts it again. Only a udiskie whose
   `HOME` and `XDG_CONFIG_HOME` name this config is restarted, and only when no other udiskie of yours
   is running, because that helper stops every one; otherwise, or without the helper, the line names
   the command to run yourself. The step writes nothing and says why when udiskie is not installed,
   when a `config.yml` or `config.json` that Flea did not write is already there (udiskie would stop
   reading a `config.json` once a `config.yml` exists), when you changed Flea's own file in any way, or
   when udiskie runs with `-c`, `--config` or `--no-config`; for a file that is not Flea's, and for
   those flags, it prints the rule to add yourself, as JSON for a `config.json`. `flea --default off`
   removes the file only while it holds exactly what Flea wrote, and otherwise tells you to remove
   Flea's `device_config` entry from it yourself if it is still there. `flea --default --no-udiskie`
   skips this step; `flea --udiskie` runs this step alone and `flea --udiskie off` undoes it alone,
   leaving the default file manager, Show in folder, the bindings, the dock, the icons and the file
   chooser untouched.

5. **The Omarchy dock.** If the dock pins `folio` or `org.gnome.Nautilus`, the first of those
   pins becomes `com.thisisgm.flea` in the same slot, even when `com.thisisgm.flea` is already
   pinned elsewhere; any duplicate `com.thisisgm.flea` or extra default file manager pins are
   removed so Flea appears once in that slot while the rest of the dock keeps its order. When
   `OMARCHY_PATH` is unset or empty, Flea falls back to `~/.local/share/omarchy` and then
   `/usr/share/omarchy` before invoking `omarchy-dock`. This step skips if `omarchy-dock` is
   unavailable, if Flea is already pinned with neither default file manager present, or if neither
   file manager is pinned. The undo record is `$XDG_STATE_HOME/flea/default-dock.txt` (using
   `~/.local/state` when `XDG_STATE_HOME` is unset) and stores the first replaced default pin for
   `flea --default off` to restore. A co-pinned swap also records a digest of the intended
   normalized pin list until readback confirms it; if that swap fails, writes only a partial list,
   or times out without landing the exact swap, Flea preserves any prior undo record,
   `flea --default off` restores and executes only that prior saved undo (if one existed), and an
   untouched personal `com.thisisgm.flea` pin is left in place. The dock pin keeps
   `Icon=com.thisisgm.flea` (with `X-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo` for the floating
   titlebar) so Omarchy renders Flea's bare nine-band spiral icon template from step 6 in the active
   theme's colors across `papercraft` and `arcade`, and falls back to Flea's static icon on
   `original`. If an earlier pre-0.7.0 Flea release wrote a marked
   `~/.local/share/applications/com.thisisgm.flea.desktop` folder-icon override alongside a legacy
   2-line `default-dock.txt` record, running `flea --default` or `flea --default off` cleanly
   removes or restores only that unmodified recorded override back to `Icon=com.thisisgm.flea`;
   new 0.7.0+ dock records carry `legacy-icon=none` and never modify or delete any pre-existing,
   unmarked, or user-edited `.desktop` file.

6. **Omarchy themeable icons.** For each built-in set present under `$OMARCHY_PATH/icons/`
   (`papercraft` and `arcade`), Flea installs `com.thisisgm.flea.svg.tpl` (bare nine-band spiral for
   the dock and launcher) and `com.thisisgm.flea-logo.svg.tpl` (floating titlebar, named by
   `X-Omarchy-Titlebar-Icon`) under `~/.config/omarchy/icons/<set>/` and runs
   `omarchy-theme-set-icons`. On standalone `install.sh` installs, when `papercraft` or `arcade` is
   active and `~/.local/share/icons/hicolor/scalable/apps/com.thisisgm.flea*.svg` still hold Flea's
   unmodified packaged static SVGs (verified against `desktop-files.json`), Flea stashes and clears
   those shadowing regular files before invoking `omarchy-theme-set-icons` so Omarchy can link its
   rendered theme icons into place; `install.sh` upgrades preserve those active Omarchy symlinks,
   and `flea --default off`, `flea --icons off`, or switching to `original` restores the standalone
   static icons cleanly. A template you customized, a custom user icon in `hicolor`, or a plain
   `com.thisisgm.flea.svg` of your own is left untouched and is never covered. A set for which
   Omarchy ships its own Flea icon is left to Omarchy. The undo record is
   `$XDG_STATE_HOME/flea/default-icons.txt`. See "Theme-matched icons" below for this step alone.
   This step skips if `omarchy-theme-set-icons` or the built-in icon sets are unavailable.

7. **The file chooser.** Everything `flea --picker` does, described in the next section. Older
   installs without chooser routing are finished by this one command.

   This step skips if the installed package lacks `flea.portal`. The command reports that no file
   chooser service is installed and continues. On such a system step 2
   also skips if the packaged `com.thisisgm.flea.FileManager1.service` is missing. Step 4 skips
   when udiskie is absent or when `--no-udiskie` is given. Skipped steps do not change the exit
   status. With no Flea package
   installed at all, step 1 refuses before any writes because
   `com.thisisgm.flea.desktop` is the proof the package landed.

Run it from a terminal inside the session, so the keys and file dialogs take effect at once: there it
also restarts xdg-desktop-portal, as described under the file chooser below.

### Or from Settings

Settings > About has the same switch, "Make Flea the default", directly under the File manager row.
Ticking it runs `flea --default --no-udiskie` and unticking it runs `flea --default off --no-udiskie`.
The commands cover the same steps described here, except step 4, which belongs to the independent
switch "Unlock encrypted drives in Flea" directly below it. That switch runs `flea --udiskie` and
`flea --udiskie off`, and its box is ticked when `~/.config/udiskie/config.yml` holds exactly Flea's
rule. It stores nothing in Flea's settings either. When udiskie is not installed, or a config that
Flea did not write is already there, or the running udiskie was started with `-c`, `--config` or
`--no-config`, the drive switch is grayed and the line under it says why. When the switch changed the
config but could not restart udiskie itself, that line says "Restart udiskie to apply this change."
After either default switch run goes through, the file manager switch also runs
`systemctl --user try-restart xdg-desktop-portal.service`, so file dialogs follow at once instead of
at the next login; `try-restart` leaves a portal that is not running alone. If that restart fails
the switch still stands, and the line under it says "File dialogs follow after xdg-desktop-portal
restarts." The command makes the same restart itself only when its output is a terminal, so the
switch's run, whose output it reads, restarts nothing and the portal restarts once. The file manager
switch is on when `xdg-mime query default inode/directory` and
`xdg-mime query default x-scheme-handler/trash` both answer `com.thisisgm.flea.desktop` and no
Omarchy dock default file manager pin (`folio` or `org.gnome.Nautilus`) remains unclaimed; on
non-Omarchy systems, or when `omarchy-dock` is missing, fails, or times out, the dock probe
silently reports no unclaimed pin so the switch follows the MIME answers alone. Those answers are
read again on each About open (keeping the switch inert until the current read lands, independent
of package metadata queries) and after every run (triggering a fresh read before re-enabling the
switch if About was reopened while a run was in progress), so the switch shows what the desktop
will do for folders, `trash://`, and the dock rather than what was clicked (a partial claim,
including an existing default setup whose dock still pins `folio` or `org.gnome.Nautilus`, shows
unchecked so ticking repairs it in one click). The line under it says what happened: that folders, Show in folder and file
dialogs open Flea; that file dialogs were left out because the package's portal files are missing
(step 7's skip); or the first line flea printed when a step failed. On a build with no Flea desktop
entry installed the switch is grayed and asks you to install a package first, which is step 1's
refusal said before you press it.

### Theme-matched icons

On Omarchy 4.6 the dock, launcher and titlebar icons follow the theme without any command. The first
time a Flea window has drawn, Flea runs `flea --icons sync` in the background. That writes the icon
templates from step 6 into your own `~/.config/omarchy/icons/` and, on standalone `install.sh`
installs, temporarily stashes and clears Flea's unmodified packaged static SVGs under
`~/.local/share/icons/hicolor/scalable/apps/` while `papercraft` or `arcade` is active so Omarchy
can link its rendered theme icons (restoring static fallback for any icon the active theme does not
render, without repeating redraws on later launches). Flea does not become the default for anything.
Later launches compare the files with the record and stop there. After an upgrade the same run
refreshes a template you have not edited. When you switch the icon set to `original` or another
non-built-in set, `flea --icons sync` writes no templates and restores any stashed standalone static
icons once Omarchy's symlinks are removed. It does nothing when `omarchy-theme-set-icons` is absent
or when `XDG_STATE_HOME` points outside your home, and it does not bring back a template you deleted.

```bash
flea --icons
flea --icons sync
flea --icons off
```

`flea --icons` installs the templates now, including any you deleted. `flea --icons sync` is the
background run by hand. `flea --icons off` removes the templates you have not edited and writes
`$XDG_STATE_HOME/flea/default-icons.off`, so no later launch installs them again; `flea --default off`
does the same. `flea --icons` or `flea --default` turns them back on.

### Undo

```bash
flea --default off
```

Removes `com.thisisgm.flea.desktop` from `inode/directory` and `x-scheme-handler/trash` in
`~/.config/mimeapps.list`, restoring any preserved explicit handler list in order or falling back
to the system default (Folio on stock Omarchy 4.6) when no user list existed, deletes
`~/.local/share/dbus-1/services/org.freedesktop.FileManager1.service` and the two directories it
created when nothing else is in them, so "Show in folder" goes back to whichever packaged
registration D-Bus reads first, and removes the marked block from
`~/.config/hypr/bindings.lua` byte for byte, then reloads, deletes `~/.config/udiskie/config.yml`
and the `udiskie` folder when nothing else is in it, then restarts udiskie the same way, so its
own passphrase dialog is back, and undoes the file-chooser step exactly
as `flea --picker off` does. `flea --default off --no-udiskie` does the same without touching
udiskie's rule; `flea --udiskie off` removes only that rule and restarts udiskie. Unticking
"Make Flea the default" in Settings > About runs `flea --default off --no-udiskie`, and the
independent drive switch runs `flea --udiskie off`. Explicit user handler lists in
`~/.config/mimeapps.list` are preserved behind Flea on claim and restored in order on `off`; if you
ever need to restore a handler manually, the first run printed its id as `was <id>`, and
`xdg-mime default <id> inode/directory` and `xdg-mime default <id> x-scheme-handler/trash` put
those pins back.

If Flea swapped a dock pin, undo restores the recorded app in Flea's current slot and removes
the record. If you already pinned that app elsewhere, undo removes Flea and keeps the app where
you put it. If you already unpinned Flea, undo clears the record and keeps your current dock.
Undo also removes any legacy Flea-marked `~/.local/share/applications/com.thisisgm.flea.desktop`
icon override (or restores `Icon=com.thisisgm.flea` in place for standalone installs), even if Flea
was already unpinned manually.

If Flea installed Omarchy icon templates, undo removes only the templates whose contents still match
the SHA-256 hashes recorded in `$XDG_STATE_HOME/flea/default-icons.txt`, prunes empty overlay
folders, removes the record, runs `omarchy-theme-set-icons` so Omarchy drops its rendered symlinks,
and restores any stashed standalone static icons back into `~/.local/share/icons/hicolor/scalable/apps/`.
User-edited templates and custom user icons are left untouched. The icons then stay off until you run
`flea --icons` or `flea --default`.

### What `pacman -Rns flea` leaves behind

Everything the package installed goes, as above. The edits `flea --default` made are per-user state,
and pacman neither knows nor should know about them, so they stay. Its chooser edits are covered by
the next section:

- `inode/directory` and `x-scheme-handler/trash` entries naming `com.thisisgm.flea.desktop` in
  `~/.config/mimeapps.list`. Once the binary is gone, `xdg-mime query default` skips the entry
  when its `Exec` is missing from `PATH`. Remove only `com.thisisgm.flea.desktop` from a shared
  semicolon-separated list to preserve existing handler choices (or delete the line if Flea is
  its only entry), or run `xdg-mime default folio.desktop inode/directory` and
  `xdg-mime default folio.desktop x-scheme-handler/trash` on Omarchy 4.6.
- The block between `-- flea --default: begin` and `-- flea --default: end` in
  `~/.config/hypr/bindings.lua`. With no `flea` on `PATH` the two keys would do nothing. Delete the
  block and run `hyprctl reload`.
- `~/.local/share/dbus-1/services/org.freedesktop.FileManager1.service`. This one is not inert, and
  it is the reason to run the undo before the removal: it still names
  `/usr/lib/flea/flea-filemanager1`, which pacman has taken away, and D-Bus does not fall through to
  the next claimant when the first one will not start. With the file in place and no
  such binary, the call answers
  `org.freedesktop.DBus.Error.Spawn.ExecFailed: Failed to execute program`, and the packaged
  registration behind it never runs. Its first line says it was written by `flea --default`; delete
  it, or run `flea --default off` while the binary is still there.

- `~/.config/udiskie/config.yml`. Not inert either: with Flea gone, udiskie still leaves a locked
  drive alone, and nothing asks for its passphrase. Its first line says it was written by
  `flea --default`; delete it and run
  `omarchy-restart-app udiskie --automount --no-notify --no-tray`, or run `flea --default off` or
  `flea --udiskie off` while the binary is still there.

- The dock pin and `$XDG_STATE_HOME/flea/default-dock.txt`, if Flea swapped a pin. Run
  `flea --default off` before removing the package to restore the previous app.

- The Omarchy icon templates under `~/.config/omarchy/icons/` and
  `$XDG_STATE_HOME/flea/default-icons.txt`. The first launch on Omarchy 4.6 installs them even if you
  never ran `flea --default`. Run `flea --icons off` or `flea --default off` before removing the
  package so Omarchy drops the rendered icons cleanly.

The clean order is `flea --default off` before `sudo pacman -Rns flea`, after which there is nothing
to do by hand. `flea --default off` leaves `~/.config/mimeapps.list` in place even when it was the
one that created it, holding an empty `[Default Applications]` section: the file is the desktop's,
other tools write to it too, and an empty section is harmless.

## Make Flea the file chooser

Every application that asks the desktop to pick a file, from `omarchy tailscale send` to a Flatpak,
goes through the XDG portal: it calls `org.freedesktop.portal.FileChooser`, and xdg-desktop-portal
hands that to whichever backend the configuration prefers. Omarchy 4.6 prefers Folio and falls
back to GTK (`folio;gtk`). Older Omarchy releases and other setups may use xdg-desktop-portal-gtk.
The Flea package registers its backend. Set the per-user preference with:

```bash
flea --picker
```

This writes one key to `~/.config/xdg-desktop-portal/portals.conf`:

```ini
[preferred]
org.freedesktop.impl.portal.FileChooser=flea;gtk
```

If `~/.config/xdg-desktop-portal/hyprland-portals.conf` exists, xdg-desktop-portal reads that file and
ignores `portals.conf`, so the same key goes there instead. Omarchy 4.6 sets `folio;gtk` in that
file. The claim saves that route in a comment for `flea --picker off` to restore and keeps the
existing `default` and `Secret` routes:

```ini
[preferred]
default=hyprland;gtk
# flea replaced: org.freedesktop.impl.portal.FileChooser=folio;gtk
org.freedesktop.impl.portal.FileChooser=flea;gtk
org.freedesktop.impl.portal.Secret=gnome-keyring
```

It also writes an additive block in `~/.config/hypr/bindings.lua` beside the one
`flea --default` writes:

```lua
-- flea --picker: begin. Written by `flea --picker`; `flea --picker off` removes the block whole.
o.window("com.thisisgm.flea.picker", { tag = "+floating-window" })
-- flea --picker: end.
```

That is Omarchy's own treatment for a prompt, not a size Flea invented:
`/usr/share/omarchy/default/hypr/apps/system.lua` tags `xdg-desktop-portal-gtk`'s windows the same
way, and Omarchy's tag rules are what then float, center and size them. The picker carries its own
app id, `com.thisisgm.flea.picker`, so this rule reaches the chooser and never the file manager
window. As with the keys, the file is written, `hyprctl reload` runs, `hyprctl configerrors` is read,
and a config that no longer loads is put back as it was.

**It writes no `default=` line**, and that is the whole design. xdg-desktop-portal
collects every configuration file it can find into an ordered list, the user's first, and resolves each
interface through them in turn: an interface this file does not name falls through to the next file,
which on Omarchy is `/usr/share/xdg-desktop-portal/hyprland-portals.conf` and its `default=hyprland;gtk`.
So ScreenCast, Screenshot, GlobalShortcuts and InputCapture still resolve to hyprland, and Account,
Email and DynamicLauncher still resolve to gtk, exactly as before. `gtk` stays behind `flea` on Flea's
own line for the same reason: if `flea.portal` ever goes missing, there is still a chooser.

xdg-desktop-portal reads its configuration once, at startup, so a live session keeps the old routing
until it is restarted. Run at a terminal, `flea --picker`, `flea --default` and both `off` forms do
that themselves with `systemctl --user try-restart xdg-desktop-portal.service`, the Settings switch's
own restart, and say `xdg-desktop-portal restarted if it was running, so file dialogs follow now`.
With their output piped or redirected, as Settings runs them and as a script capturing them does,
they restart nothing, since the caller may own the restart, and a refused restart is reported the same
way: the line names the command to run instead:

```bash
systemctl --user restart xdg-desktop-portal
```

A claim refused before it wrote anything restarts nothing and prints neither line.

The picker that then opens is Flea: the same rows, icons, theme and keys as the window, with a check
box in front of every row a caller can receive. Space toggles marks (or fills `Filename` in Save
dialogs), Enter walks into a directory, fills `Filename` on a file in Save dialogs, or submits the
marked items (or the file under the cursor when nothing is marked), Backspace climbs, and Escape
clears an active filter or cancels the chooser. `.` shows and hides the directory's dotfiles, the
same re-read the window makes; a preset's toggleHidden chord does the same.

### Undo

```bash
flea --picker off
```

puts back the backend a `# flea replaced:` comment names, or removes Flea's line when there is no
comment, in `portals.conf` and in any `<desktop>-portals.conf` beside it, and removes `portals.conf`
when Flea's line was all it held. It removes the Hyprland block byte for byte. Restart
xdg-desktop-portal again and the previous chooser is back.

### What `pacman -Rns flea` leaves behind

`~/.config/xdg-desktop-portal/portals.conf` is per-user state like `mimeapps.list` above, so it stays.
With no `flea.portal` installed, xdg-desktop-portal logs that the requested backend does not exist and
takes the next name on the line, which is `gtk`, so the desktop keeps a working chooser either way.
The same goes for `hyprland-portals.conf` when Flea's line went there. The `flea --picker` block in
`~/.config/hypr/bindings.lua` stays too, inert with no Flea window to match: delete it and run
`hyprctl reload`. The clean order is `flea --picker off` before `sudo pacman -Rns flea`.

## Uninstall

```bash
flea --default off
omarchy pkg drop flea
```

`sudo pacman -Rns flea` removes the package directly if you prefer pacman. An older AUR install
removes the same way under its own name, `flea-bin` or `flea-git`.
Every packaged file listed in "What lands on disk" above goes, including the directories the install
created. The package carries no `.INSTALL` scriptlet, so nothing is created outside the file list
pacman tracks, and the desktop and icon caches are re-indexed by Arch's own
`update-desktop-database` and `gtk-update-icon-cache` hooks on both Install and Remove.

Removal also runs Flea's own `flea.hook` before any file goes. It prints `flea --default off`,
`flea --icons off` and `flea --picker off`, because what those commands undo lives in each user's
home, where pacman never reaches. Run them before removal; once Flea is gone, the two "What `pacman -Rns flea`
leaves behind" sections above name each file to delete by hand. Moving from an AUR package to
`flea` removes one package too, so the note appears then as well; its first line says it only
matters when Flea is leaving for good.

## Why the Exec line reads `flea --gui %u`

`%u` because desktop launchers pass both `trash:///` and local `file://` URIs to Flea: `trash://`
and `trash:///` open Flea's built-in Trash browser directly, local `file://` URIs decode to their
filesystem paths, and `%f` would drop non-filesystem schemes like `trash:///`.

`--gui` because a desktop entry should name the mode it means, not because the launch would
otherwise land somewhere else. Bare `flea` opens the window too, and reads no stdio to decide it, so
the flag changes nothing today: it is the contract that keeps this entry correct if bare ever stops
meaning the window. Launcher stdio is beside the point either way, and tested desktop launchers
hand over none: glib routes the launch through the session bus, so the child's stdio is the user
manager's.

`StartupWMClass` matches the GPUI window's `APP_ID`, `com.thisisgm.flea`, set in
`crates/flea-gui/src/window/mod.rs`. The retained QML entry has the same `AppId`;
`packaging/flea-package-test` still compares that pragma with the desktop entry.

## Which file manager answers "Show in folder"

Check the user journal to see which registrations D-Bus skipped:

```bash
journalctl --user -b | grep "duplicate name 'org.freedesktop.FileManager1'"
```

Every line names a registration D-Bus threw away, so the one claimant that is not on that list is
the one answering. Run `flea --default` and Flea's own file is the one that is not on it, because
`$XDG_DATA_HOME` is read before `/usr/share`; run `flea --default off` and it goes back to whichever
packaged registration is read first. Removing the file manager you are not using works too, and is
the only thing that changes the answer for a user who never runs `flea --default`.
