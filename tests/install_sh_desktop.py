"""Desktop entry, icons, metainfo, portal and D-Bus files from the Linux installer."""
import fcntl
import hashlib
import io
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tarfile
import time
import unittest

from install_sh_fixture import ARCH, InstallerTestCase

STABLE = "0.4.4"
PACKAGING = Path(__file__).resolve().parents[1] / "packaging"
SHIPPED = {
    "com.thisisgm.flea.desktop": "applications",
    "com.thisisgm.flea.svg": "icons/hicolor/scalable/apps",
    "com.thisisgm.flea-logo.svg": "icons/hicolor/scalable/apps",
    "com.thisisgm.flea.metainfo.xml": "metainfo",
    "flea.portal": "xdg-desktop-portal/portals",
    "org.freedesktop.impl.portal.desktop.flea.service": "dbus-1/services",
    "com.thisisgm.flea.FileManager1.service": "dbus-1/services",
}


def packaged(version, omit=(), overrides=None):
    overrides = overrides or {}
    members = []
    for name in SHIPPED:
        if name == "com.thisisgm.flea.desktop" or name in omit:
            continue
        payload = overrides.get(name, (PACKAGING / name).read_bytes())
        member = tarfile.TarInfo(f"flea-{version}-linux-{ARCH}/packaging/{name}")
        member.size = len(payload)
        member.mode = 0o644
        members.append((member, io.BytesIO(payload)))
    return members


class DesktopFilesTest(InstallerTestCase):
    def setUp(self):
        super().setUp()
        sys_data = self.temp / "default-sys-data"
        apps = sys_data / "applications"
        apps.mkdir(parents=True, exist_ok=True)
        (apps / "folio.desktop").write_text(
            "[Desktop Entry]\nName=Folio\nIcon=folio\n", encoding="utf-8"
        )
        (apps / "org.gnome.Nautilus.desktop").write_text(
            "[Desktop Entry]\nName=Files\nIcon=org.gnome.Nautilus\n", encoding="utf-8"
        )
        self.env["XDG_DATA_DIRS"] = str(sys_data)

    def release(self, version=STABLE, omit=(), overrides=None):
        desktop = (PACKAGING / "com.thisisgm.flea.desktop").read_bytes()
        self.server.release(
            version,
            latest=True,
            extras=packaged(version, omit, overrides=overrides),
            desktop=desktop,
        )

    def placed(self, share):
        return {name: share / folder / name for name, folder in SHIPPED.items()}

    def seed_dock_record(self, manager="folio"):
        mark = "# Written by `flea --default`; `flea --default off` removes it."
        rec = Path(self.env["HOME"]) / ".local/state/flea/default-dock.txt"
        rec.parent.mkdir(parents=True, exist_ok=True)
        rec.write_text(f"{mark}\n{manager}\n", encoding="utf-8")
        return rec

    def test_desktop_files_name_this_install_and_leave_with_it(self):
        self.release()
        share = Path(self.env["XDG_DATA_HOME"])
        foreign = share / "metainfo/com.thisisgm.flea.metainfo.xml"
        foreign.parent.mkdir(parents=True)
        foreign.write_text("mine\n")
        result = self.install("--stable")
        self.assertIn(f"left {foreign} in place", result.stderr)
        files = self.placed(share)
        self.assertEqual(foreign.read_text(), "mine\n")
        for name in ("com.thisisgm.flea.svg", "com.thisisgm.flea-logo.svg", "flea.portal"):
            self.assertEqual(files[name].read_bytes(), (PACKAGING / name).read_bytes(), name)
        desktop = files["com.thisisgm.flea.desktop"].read_text().splitlines()
        self.assertIn(f"Exec={self.bin}/flea --gui %u", desktop)
        self.assertIn("MimeType=inode/directory;x-scheme-handler/trash;", desktop)
        helpers = self.current / "lib/flea"
        portal = files["org.freedesktop.impl.portal.desktop.flea.service"].read_text().splitlines()
        self.assertIn("Name=org.freedesktop.impl.portal.desktop.flea", portal)
        self.assertIn(f"Exec={helpers}/flea-portal", portal)
        self.assertTrue(os.access(helpers / "flea-portal", os.X_OK))
        # Only flea --default puts Flea in front of org.freedesktop.FileManager1.
        manager = files["com.thisisgm.flea.FileManager1.service"].read_text().splitlines()
        self.assertIn("Name=com.thisisgm.flea.FileManager1", manager)
        self.assertIn(f"Exec={helpers}/flea-filemanager1", manager)
        self.install("--stable")
        edited = files["flea.portal"]
        edited.write_text(edited.read_text() + "# edited\n")
        self.install("--uninstall")
        self.assertEqual(foreign.read_text(), "mine\n")
        self.assertTrue(edited.is_file(), "a file changed since install is left alone")
        for name, path in files.items():
            if path not in (foreign, edited):
                self.assertFalse(os.path.lexists(path), name)
        self.assertFalse(os.path.lexists(self.data / "desktop-files.json"))

    def test_desktop_entry_quotes_a_prefix_with_spaces(self):
        self.release()
        prefix = self.temp / "a prefix"
        self.install("--prefix", str(prefix))
        share = prefix / "share"
        desktop = (share / "applications/com.thisisgm.flea.desktop").read_text().splitlines()
        self.assertIn(f'Exec="{prefix}/bin/flea" --gui %u', desktop)
        service = share / "dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service"
        self.assertIn(f'Exec="{share}/flea/current/lib/flea/flea-portal"', service.read_text().splitlines())
        self.install("--uninstall", "--prefix", str(prefix))
        self.assertEqual(sorted(path.name for path in share.rglob("*") if path.is_file()), [])

    def test_reinstall_prunes_omitted_files_and_keeps_an_edited_copy(self):
        self.release()
        share = Path(self.env["XDG_DATA_HOME"])
        self.install("--stable")
        files = self.placed(share)
        edited = files["com.thisisgm.flea-logo.svg"]
        edited.write_text(edited.read_text() + "<!-- edited -->\n")
        omitted = ("flea.portal", "com.thisisgm.flea-logo.svg")
        self.release("0.4.5", omit=omitted)
        result = self.install("--stable")
        self.assertIn(f"left {edited} in place", result.stderr)
        self.assertFalse(os.path.lexists(files["flea.portal"]), "an unchanged owned file is pruned")
        self.assertIn("<!-- edited -->", edited.read_text(), "a user-edited copy is left alone")
        manifest = json.loads((self.data / "desktop-files.json").read_text())
        self.assertNotIn("xdg-desktop-portal/portals/flea.portal", manifest)
        self.assertNotIn("icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg", manifest)
        self.assertIn("applications/com.thisisgm.flea.desktop", manifest)

    def test_unquotable_install_paths_skip_exec_rewrites_and_services(self):
        self.release()
        bin_dir = self.temp / "bin$dir"
        self.install("--stable", FLEA_BIN_DIR=str(bin_dir))
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = (share / "applications/com.thisisgm.flea.desktop").read_text().splitlines()
        self.assertIn("Exec=flea --gui %u", desktop)
        self.assertTrue((share / "xdg-desktop-portal/portals/flea.portal").is_file())
        self.install("--uninstall", FLEA_BIN_DIR=str(bin_dir))
        prefix = self.temp / "a$prefix"
        self.install("--prefix", str(prefix))
        share = prefix / "share"
        desktop = (share / "applications/com.thisisgm.flea.desktop").read_text().splitlines()
        self.assertIn("Exec=flea --gui %u", desktop)
        for name, folder in SHIPPED.items():
            if folder.startswith(("dbus-1", "xdg-desktop-portal")):
                self.assertFalse(os.path.lexists(share / folder / name), f"{name} is left out")

    def test_service_with_arguments_is_skipped(self):
        desktop = (PACKAGING / "com.thisisgm.flea.desktop").read_bytes()
        omitted = "org.freedesktop.impl.portal.desktop.flea.service"
        extras = packaged(STABLE, omit=(omitted,))
        payload = b"[D-BUS Service]\nName=org.freedesktop.impl.portal.desktop.flea\nExec=/usr/lib/flea/flea-portal --flag\n"
        member = tarfile.TarInfo(f"flea-{STABLE}-linux-{ARCH}/packaging/{omitted}")
        member.size, member.mode = len(payload), 0o644
        extras.append((member, io.BytesIO(payload)))
        self.server.release(STABLE, latest=True, extras=extras, desktop=desktop)
        result = self.install("--stable")
        share = Path(self.env["XDG_DATA_HOME"])
        self.assertIn(f"skipped {omitted}", result.stderr)
        self.assertFalse(os.path.lexists(share / "dbus-1/services" / omitted))
        self.assertFalse(os.path.lexists(share / "xdg-desktop-portal/portals/flea.portal"))
        self.assertTrue((share / "applications/com.thisisgm.flea.desktop").is_file())

    def test_legacy_dock_icon_override_migrates_on_upgrade_and_cleans_up_on_uninstall(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        self.release(STABLE)
        share = Path(self.env["XDG_DATA_HOME"])
        self.install("--stable")
        desktop = share / "applications/com.thisisgm.flea.desktop"
        original = desktop.read_text()
        self.assertIn("\nIcon=com.thisisgm.flea\n", original)

        # Simulate legacy PR #1156 inline dock folder icon override.
        self.seed_dock_record("folio")
        overridden = original.replace(
            "\nIcon=com.thisisgm.flea\n",
            f"\n{icon_mark}\nIcon=folio\n",
            1,
        )
        desktop.write_text(overridden)

        # Upgrade to a newer version migrates back to Icon=com.thisisgm.flea cleanly.
        upgraded_src = (PACKAGING / "com.thisisgm.flea.desktop").read_text().replace(
            "Comment=Fast, keyboard-first file manager",
            "Comment=Fast, keyboard-first file manager (0.4.5)",
            1,
        ).encode("utf-8")
        self.server.release("0.4.5", latest=True, extras=packaged("0.4.5"), desktop=upgraded_src)
        result = self.install("--stable")
        self.assertNotIn("left ", result.stderr)

        after_upgrade = desktop.read_text()
        self.assertIn("Comment=Fast, keyboard-first file manager (0.4.5)\n", after_upgrade)
        self.assertNotIn(icon_mark, after_upgrade)
        self.assertIn("\nIcon=com.thisisgm.flea\n", after_upgrade)
        self.assertIn("\nX-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo\n", after_upgrade)
        manifest = json.loads((self.data / "desktop-files.json").read_text())
        self.assertEqual(
            manifest["applications/com.thisisgm.flea.desktop"],
            hashlib.sha256(after_upgrade.encode("utf-8")).hexdigest(),
        )

        # Uninstall cleans up the installer-owned .desktop even with a legacy inline override active.
        desktop.write_text(
            after_upgrade.replace("\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1)
        )
        self.install("--uninstall")
        self.assertFalse(os.path.lexists(desktop))
        self.assertFalse(os.path.lexists(self.data / "desktop-files.json"))

    def test_user_edited_desktop_with_icon_marker_is_left_alone(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        for label, mutate in [
            (
                "edited-name",
                lambda text: text.replace("Name=Flea\n", "Name=My Flea\n", 1).replace(
                    "\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1
                ),
            ),
            (
                "edited-exec",
                lambda text: text.replace(" --gui %u\n", " --gui --custom %u\n", 1).replace(
                    "\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1
                ),
            ),
            (
                "custom-icon-only",
                lambda text: text.replace(
                    "\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=my-custom-icon\n", 1
                ),
            ),
        ]:
            self.release(STABLE)
            self.seed_dock_record("folio")
            share = Path(self.env["XDG_DATA_HOME"])
            self.install("--stable")
            desktop = share / "applications/com.thisisgm.flea.desktop"
            edited = mutate(desktop.read_text(encoding="utf-8"))
            desktop.write_text(edited, encoding="utf-8")

            self.release("0.4.5")
            up = self.install("--stable")
            self.assertIn(f"left {desktop} in place", up.stderr, label)
            self.assertEqual(desktop.read_text(encoding="utf-8"), edited, label)

            un = self.install("--uninstall")
            self.assertIn(f"left {desktop} in place", un.stderr, label)
            self.assertEqual(desktop.read_text(encoding="utf-8"), edited, label)
            desktop.unlink()

    def test_existing_route_a_override_prompts_default_off_on_standalone_install(self):
        mark = "# Written by `flea --default`; `flea --default off` removes it."
        self.release(STABLE)
        self.seed_dock_record("folio")
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = share / "applications/com.thisisgm.flea.desktop"
        desktop.parent.mkdir(parents=True, exist_ok=True)
        packaged_text = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8")
        route_a = f"{mark}\n" + packaged_text.replace("\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1)
        desktop.write_text(route_a, encoding="utf-8")

        res = self.install("--stable")
        self.assertIn(
            f"left {desktop} in place, written by `flea --default`; run `flea --default off` and rerun the installer",
            res.stderr,
        )
        self.assertNotIn("Flea did not write it", res.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), route_a)

        # An edited Route A override (Name=My Flea) is treated as foreign, not offered for flea --default off.
        edited_a = route_a.replace("Name=Flea\n", "Name=My Flea\n", 1)
        desktop.write_text(edited_a, encoding="utf-8")
        edited_res = self.install("--stable")
        self.assertIn(f"left {desktop} in place, Flea did not write it", edited_res.stderr)
        self.assertNotIn("run `flea --default off`", edited_res.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), edited_a)

        # A CRLF-converted marker is not removed by `flea --default off`, so do not offer that recovery loop.
        crlf = route_a.replace("\n", "\r\n").encode("utf-8")
        desktop.write_bytes(crlf)
        crlf_res = self.install("--stable")
        self.assertIn(f"left {desktop} in place, Flea did not write it", crlf_res.stderr)
        self.assertNotIn("run `flea --default off`", crlf_res.stderr)
        self.assertEqual(desktop.read_bytes(), crlf)
        manifest = json.loads((self.data / "desktop-files.json").read_text(encoding="utf-8"))
        self.assertNotIn("applications/com.thisisgm.flea.desktop", manifest)

        # A symlink to a marked override is still rejected as foreign (never followed).
        backed = self.temp / "marked-target.desktop"
        backed.write_text(route_a, encoding="utf-8")
        desktop.unlink()
        desktop.symlink_to(backed)
        sym_res = self.install("--stable")
        self.assertIn(f"left {desktop} in place, Flea did not write it", sym_res.stderr)
        self.assertNotIn("run `flea --default off`", sym_res.stderr)
        self.assertTrue(desktop.is_symlink())
        desktop.unlink()

        # Uninstall leaves a plain foreign desktop intact with the standard diagnostic.
        foreign = "[Desktop Entry]\nName=Mine\nExec=flea --gui %u\nIcon=custom\n"
        desktop.write_text(foreign, encoding="utf-8")
        for_res = self.install("--stable")
        self.assertIn(f"left {desktop} in place, Flea did not write it", for_res.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), foreign)

    def test_unmanifested_rewritten_exec_route_a_does_not_advertise_default_off(self):
        mark = "# Written by `flea --default`; `flea --default off` removes it."
        self.release(STABLE)
        self.seed_dock_record("folio")
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = share / "applications/com.thisisgm.flea.desktop"
        desktop.parent.mkdir(parents=True, exist_ok=True)
        packaged_text = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8")
        rewritten_base = packaged_text.replace("Exec=flea ", f"Exec={self.bin}/flea ", 1)
        rewritten_route_a = f"{mark}\n" + rewritten_base.replace(
            "\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1
        )
        desktop.write_text(rewritten_route_a, encoding="utf-8")

        # Without a matching system desktop file or desktop-files.json digest, Rust cannot remove it.
        res = self.install("--stable")
        self.assertIn(f"left {desktop} in place, Flea did not write it", res.stderr)
        self.assertNotIn("run `flea --default off`", res.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), rewritten_route_a)

        # When desktop-files.json DOES record the rewritten base digest, Rust can remove it so hint applies.
        manifest_path = self.data / "desktop-files.json"
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        manifest["applications/com.thisisgm.flea.desktop"] = hashlib.sha256(
            rewritten_base.encode("utf-8")
        ).hexdigest()
        manifest_path.write_text(json.dumps(manifest, sort_keys=True) + "\n", encoding="utf-8")
        res_manifested = self.install("--stable")
        self.assertIn(
            f"left {desktop} in place, written by `flea --default`; run `flea --default off` and rerun the installer",
            res_manifested.stderr,
        )

    def test_route_a_undo_hint_gates_on_same_user_data_root(self):
        mark = "# Written by `flea --default`; `flea --default off` removes it."
        self.release(STABLE)
        self.seed_dock_record("folio")
        packaged_text = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8")

        # 1a. Distinct roots with a manifest-backed Route A override (XDG_DATA_HOME=D != P/share).
        prefix = self.temp / "prefix-manifest"
        p_share = prefix / "share"
        other_bin = self.temp / "other-bin"
        self.install("--stable", XDG_DATA_HOME=str(p_share), FLEA_BIN_DIR=str(other_bin))
        desktop = p_share / "applications/com.thisisgm.flea.desktop"
        manifest_path = p_share / "flea/desktop-files.json"
        orig_desktop = desktop.read_text(encoding="utf-8")
        self.assertIn(f"Exec={other_bin}/flea --gui %u\n", orig_desktop)
        orig_digest = json.loads(manifest_path.read_text(encoding="utf-8"))[
            "applications/com.thisisgm.flea.desktop"
        ]
        self.assertEqual(orig_digest, hashlib.sha256(orig_desktop.encode("utf-8")).hexdigest())

        route_a = f"{mark}\n" + orig_desktop.replace(
            "\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1
        )
        desktop.write_text(route_a, encoding="utf-8")

        distinct_dir = self.temp / "distinct-xdg-data"
        distinct_dir.mkdir()
        res_distinct = self.install(
            "--stable", "--prefix", str(prefix), XDG_DATA_HOME=str(distinct_dir)
        )
        self.assertIn(f"left {desktop} in place, Flea did not write it", res_distinct.stderr)
        self.assertNotIn("run `flea --default off`", res_distinct.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), route_a)
        self.assertEqual(
            json.loads(manifest_path.read_text(encoding="utf-8"))[
                "applications/com.thisisgm.flea.desktop"
            ],
            orig_digest,
        )

        # Missing distinct XDG_DATA_HOME also suppresses the undo hint.
        missing_dir = self.temp / "missing-xdg-data"
        res_missing = self.install(
            "--stable", "--prefix", str(prefix), XDG_DATA_HOME=str(missing_dir)
        )
        self.assertIn(f"left {desktop} in place, Flea did not write it", res_missing.stderr)
        self.assertNotIn("run `flea --default off`", res_missing.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), route_a)

        # 1b. Distinct roots with a bundled-base-only Route A override (no prior manifest).
        prefix_bundled = self.temp / "prefix-bundled"
        bundled_share = prefix_bundled / "share"
        bundled_desktop = bundled_share / "applications/com.thisisgm.flea.desktop"
        bundled_desktop.parent.mkdir(parents=True, exist_ok=True)
        bundled_route_a = f"{mark}\n" + packaged_text.replace(
            "\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1
        )
        bundled_desktop.write_text(bundled_route_a, encoding="utf-8")

        res_bundled_distinct = self.install(
            "--stable", "--prefix", str(prefix_bundled), XDG_DATA_HOME=str(distinct_dir)
        )
        self.assertIn(
            f"left {bundled_desktop} in place, Flea did not write it",
            res_bundled_distinct.stderr,
        )
        self.assertNotIn("run `flea --default off`", res_bundled_distinct.stderr)
        self.assertEqual(bundled_desktop.read_text(encoding="utf-8"), bundled_route_a)

        # 1c. Distinct roots with a system-packaged base Route A override (no prior manifest).
        sys_pkg = self.temp / "sys-pkg-base"
        sys_apps = sys_pkg / "applications"
        sys_apps.mkdir(parents=True, exist_ok=True)
        (sys_apps / "folio.desktop").write_text(
            "[Desktop Entry]\nName=Folio\nIcon=folio\n", encoding="utf-8"
        )
        sys_base_text = packaged_text.replace("Exec=flea ", "Exec=/usr/bin/flea ", 1)
        (sys_apps / "com.thisisgm.flea.desktop").write_text(sys_base_text, encoding="utf-8")
        prefix_sys = self.temp / "prefix-sys"
        sys_desktop = prefix_sys / "share/applications/com.thisisgm.flea.desktop"
        sys_desktop.parent.mkdir(parents=True, exist_ok=True)
        sys_route_a = f"{mark}\n" + sys_base_text.replace(
            "\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1
        )
        sys_desktop.write_text(sys_route_a, encoding="utf-8")

        res_sys_distinct = self.install(
            "--stable",
            "--prefix",
            str(prefix_sys),
            XDG_DATA_HOME=str(distinct_dir),
            XDG_DATA_DIRS=str(sys_pkg),
        )
        self.assertIn(
            f"left {sys_desktop} in place, Flea did not write it", res_sys_distinct.stderr
        )
        self.assertNotIn("run `flea --default off`", res_sys_distinct.stderr)
        self.assertEqual(sys_desktop.read_text(encoding="utf-8"), sys_route_a)

        # 1d. Uncertain roots (relative XDG_DATA_HOME or empty HOME + empty XDG_DATA_HOME) omit the hint.
        state_dir = self.temp / "explicit-state"
        state_rec = state_dir / "flea/default-dock.txt"
        state_rec.parent.mkdir(parents=True, exist_ok=True)
        state_rec.write_text(f"{mark}\nfolio\n", encoding="utf-8")
        for label, extra_env in (
            ("relative-xdg-data-home", {"XDG_DATA_HOME": "relative/data"}),
            ("missing-home", {"XDG_DATA_HOME": "", "HOME": "", "XDG_STATE_HOME": str(state_dir)}),
        ):
            res_uncertain = self.install("--stable", "--prefix", str(prefix), **extra_env)
            self.assertIn(
                f"left {desktop} in place, Flea did not write it", res_uncertain.stderr, label
            )
            self.assertNotIn("run `flea --default off`", res_uncertain.stderr, label)
            self.assertEqual(desktop.read_text(encoding="utf-8"), route_a, label)

        # 2. Shared root (XDG_DATA_HOME=P/share) emits the undo hint for all three base sources.
        for label, pref, target_desktop, expected_text, extra_env in (
            ("manifest", prefix, desktop, route_a, {"XDG_DATA_HOME": str(p_share)}),
            (
                "bundled",
                prefix_bundled,
                bundled_desktop,
                bundled_route_a,
                {"XDG_DATA_HOME": str(bundled_share)},
            ),
            (
                "system",
                prefix_sys,
                sys_desktop,
                sys_route_a,
                {"XDG_DATA_HOME": str(prefix_sys / "share"), "XDG_DATA_DIRS": str(sys_pkg)},
            ),
        ):
            res_shared = self.install("--stable", "--prefix", str(pref), **extra_env)
            self.assertIn(
                f"left {target_desktop} in place, written by `flea --default`; run `flea --default off` and rerun the installer",
                res_shared.stderr,
                label,
            )
            self.assertNotIn("Flea did not write it", res_shared.stderr, label)
            self.assertEqual(target_desktop.read_text(encoding="utf-8"), expected_text, label)

        # 3a. Symlink-equivalent root: XDG_DATA_HOME symlinked to P/share.
        xdg_link = self.temp / "xdg-data-symlink"
        xdg_link.symlink_to(p_share)
        res_xdg_sym = self.install(
            "--stable", "--prefix", str(prefix), XDG_DATA_HOME=str(xdg_link)
        )
        self.assertIn(
            f"left {desktop} in place, written by `flea --default`; run `flea --default off` and rerun the installer",
            res_xdg_sym.stderr,
        )
        self.assertNotIn("Flea did not write it", res_xdg_sym.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), route_a)

        # 3b. Symlink-equivalent root: P/share symlinked to XDG_DATA_HOME.
        real_xdg = self.temp / "real-xdg-share"
        real_desktop = real_xdg / "applications/com.thisisgm.flea.desktop"
        real_desktop.parent.mkdir(parents=True, exist_ok=True)
        real_desktop.write_text(bundled_route_a, encoding="utf-8")
        prefix_sym = self.temp / "prefix-share-symlink"
        prefix_sym.mkdir()
        (prefix_sym / "share").symlink_to(real_xdg)
        res_prefix_sym = self.install(
            "--stable", "--prefix", str(prefix_sym), XDG_DATA_HOME=str(real_xdg)
        )
        self.assertIn(
            f"left {real_desktop} in place, written by `flea --default`; run `flea --default off` and rerun the installer",
            res_prefix_sym.stderr,
        )
        self.assertNotIn("Flea did not write it", res_prefix_sym.stderr)
        self.assertEqual(real_desktop.read_text(encoding="utf-8"), bundled_route_a)

        # 3c. Empty XDG_DATA_HOME falls back to HOME/.local/share (symlinked to P/share).
        home_local_share = Path(self.env["HOME"]) / ".local/share"
        home_local_share.parent.mkdir(parents=True, exist_ok=True)
        home_local_share.symlink_to(p_share)
        res_home_fallback = self.install(
            "--stable", "--prefix", str(prefix), XDG_DATA_HOME=""
        )
        self.assertIn(
            f"left {desktop} in place, written by `flea --default`; run `flea --default off` and rerun the installer",
            res_home_fallback.stderr,
        )
        self.assertNotIn("Flea did not write it", res_home_fallback.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), route_a)

    def _run_install_in_dir(self, cwd, *args, **env):
        result = subprocess.run(
            [str(PACKAGING / "install.sh"), *args],
            cwd=cwd,
            env=self.env | env,
            capture_output=True,
            text=True,
            timeout=20,
        )
        self.assertNotIn("DeprecationWarning", result.stderr)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(list(self.temp.rglob(".flea-install.*")), [])
        self.assertEqual(list(Path(self.env["TMPDIR"]).iterdir()), [])
        return result

    def _seed_relative_xdg_desktop(self, route, *, local_folio_override=True):
        default_mark = "# Written by `flea --default`; `flea --default off` removes it."
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        home = Path(self.env["HOME"])
        home.mkdir(parents=True, exist_ok=True)
        prefix = home / ".local"
        data_home = prefix / "share"
        self.release(STABLE)
        self.seed_dock_record("folio")
        self._run_install_in_dir(
            home, "--stable", "--prefix", str(prefix), XDG_DATA_HOME=str(data_home)
        )
        if local_folio_override:
            local_folio = data_home / "applications/folio.desktop"
            local_folio.write_text(
                "[Desktop Entry]\nName=Folio\nIcon=local-folio\n", encoding="utf-8"
            )
        desktop = data_home / "applications/com.thisisgm.flea.desktop"
        original = desktop.read_text(encoding="utf-8")
        self.assertIn("\nIcon=com.thisisgm.flea\n", original)
        if route == "route_b":
            edited = original.replace(
                "\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1
            )
        elif route == "route_a":
            edited = f"{default_mark}\n" + original.replace(
                "\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1
            )
        else:
            raise ValueError(route)
        edited_bytes = edited.encode("utf-8")
        desktop.write_bytes(edited_bytes)
        return home, prefix, data_home, desktop, edited_bytes

    def test_relative_xdg_data_home_preserves_route_b_edit_on_upgrade(self):
        home, prefix, _data_home, desktop, edited = self._seed_relative_xdg_desktop(
            "route_b", local_folio_override=True
        )
        res = self._run_install_in_dir(
            home, "--stable", "--prefix", str(prefix), XDG_DATA_HOME=".local/share"
        )
        self.assertIn(f"left {desktop} in place, Flea did not write it", res.stderr)
        self.assertTrue(desktop.is_file())
        self.assertEqual(desktop.read_bytes(), edited)

    def test_relative_xdg_data_home_preserves_route_b_edit_on_uninstall(self):
        home, prefix, _data_home, desktop, edited = self._seed_relative_xdg_desktop(
            "route_b", local_folio_override=True
        )
        res = self._run_install_in_dir(
            home, "--uninstall", "--prefix", str(prefix), XDG_DATA_HOME=".local/share"
        )
        self.assertIn(f"left {desktop} in place, Flea did not write it", res.stderr)
        self.assertTrue(desktop.is_file())
        self.assertEqual(desktop.read_bytes(), edited)

    def test_relative_xdg_data_home_preserves_route_a_edit_on_uninstall(self):
        home, prefix, _data_home, desktop, edited = self._seed_relative_xdg_desktop(
            "route_a", local_folio_override=True
        )
        res = self._run_install_in_dir(
            home, "--uninstall", "--prefix", str(prefix), XDG_DATA_HOME=".local/share"
        )
        self.assertIn(f"left {desktop} in place, Flea did not write it", res.stderr)
        self.assertTrue(desktop.is_file())
        self.assertEqual(desktop.read_bytes(), edited)

    def test_absolute_xdg_data_home_without_local_override_migrates_and_cleans_up(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        home, prefix, data_home, desktop, _edited = self._seed_relative_xdg_desktop(
            "route_b", local_folio_override=False
        )
        res_up = self._run_install_in_dir(
            home, "--stable", "--prefix", str(prefix), XDG_DATA_HOME=str(data_home)
        )
        self.assertNotIn("left ", res_up.stderr)
        migrated = desktop.read_text(encoding="utf-8")
        self.assertNotIn(icon_mark, migrated)
        self.assertIn("\nIcon=com.thisisgm.flea\n", migrated)

        desktop.write_text(
            migrated.replace("\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1),
            encoding="utf-8",
        )
        res_un_b = self._run_install_in_dir(
            home, "--uninstall", "--prefix", str(prefix), XDG_DATA_HOME=str(data_home)
        )
        self.assertNotIn("left ", res_un_b.stderr)
        self.assertFalse(os.path.lexists(desktop))

        home, prefix, data_home, desktop, _edited = self._seed_relative_xdg_desktop(
            "route_a", local_folio_override=False
        )
        res_un_a = self._run_install_in_dir(
            home, "--uninstall", "--prefix", str(prefix), XDG_DATA_HOME=str(data_home)
        )
        self.assertEqual(res_un_a.returncode, 0)
        self.assertFalse(os.path.lexists(desktop))

    def test_manager_icon_with_nel_or_ls_matches_rust_lf_splitting(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = share / "applications/com.thisisgm.flea.desktop"
        for label, sep in [("nel", "\u0085"), ("line-sep", "\u2028")]:
            sys_data = self.temp / f"sys-{label}"
            (sys_data / "applications").mkdir(parents=True, exist_ok=True)
            (sys_data / "applications/folio.desktop").write_text(
                f"[Desktop Entry]\nName=Folio\nIcon=custom-folder{sep}trailing\n",
                encoding="utf-8",
            )
            self.release(STABLE)
            self.seed_dock_record("folio")
            self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            base = desktop.read_text(encoding="utf-8")

            # Rust rejects Icon=custom-folder<sep>trailing and falls back to folio; user edit custom-folder stays!
            edited = base.replace(
                "\nIcon=com.thisisgm.flea\n",
                f"\n{icon_mark}\nIcon=custom-folder\n",
                1,
            )
            desktop.write_text(edited, encoding="utf-8")
            self.release("0.4.5")
            up = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            self.assertIn(f"left {desktop} in place", up.stderr, f"{label} custom-folder")
            self.assertEqual(desktop.read_text(encoding="utf-8"), edited, f"{label} custom-folder")

            # Fallback Icon=folio migrates cleanly, matching Rust's resolve_replaced_icon fallback.
            fallback_override = base.replace(
                "\nIcon=com.thisisgm.flea\n",
                f"\n{icon_mark}\nIcon=folio\n",
                1,
            )
            desktop.write_text(fallback_override, encoding="utf-8")
            up_fb = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            self.assertNotIn("left ", up_fb.stderr, f"{label} fallback folio")
            self.assertIn("\nIcon=com.thisisgm.flea\n", desktop.read_text(encoding="utf-8"), f"{label} fallback folio")
            self.install("--uninstall", XDG_DATA_DIRS=str(sys_data))
            self.assertFalse(os.path.lexists(desktop), label)

    def test_unicode_line_separators_controls_and_utf8_byte_cap_match_rust(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        for label, bad_icon in [
            ("nel", "alpha\u0085beta"),
            ("line-sep", "alpha\u2028beta"),
            ("para-sep", "alpha\u2029beta"),
            ("utf8-258-bytes", "\u00e9" * 129),
        ]:
            self.release(STABLE)
            self.seed_dock_record("folio")
            share = Path(self.env["XDG_DATA_HOME"])
            self.install("--stable")
            desktop = share / "applications/com.thisisgm.flea.desktop"
            bad = desktop.read_text(encoding="utf-8").replace(
                "\nIcon=com.thisisgm.flea\n",
                f"\n{icon_mark}\nIcon={bad_icon}\n",
                1,
            )
            desktop.write_text(bad, encoding="utf-8")
            self.release("0.4.5")
            up = self.install("--stable")
            self.assertIn(f"left {desktop} in place", up.stderr, label)
            self.assertEqual(desktop.read_text(encoding="utf-8"), bad, label)
            un = self.install("--uninstall")
            self.assertIn(f"left {desktop} in place", un.stderr, label)
            self.assertEqual(desktop.read_text(encoding="utf-8"), bad, label)
            desktop.unlink()

        # Exactly 256 UTF-8 bytes is preserved if unknown, and migrates when backed by folio.desktop.
        ok_icon = "\u00e9" * 128
        self.assertEqual(len(ok_icon.encode("utf-8")), 256)
        self.release(STABLE)
        self.seed_dock_record("folio")
        share = Path(self.env["XDG_DATA_HOME"])
        self.install("--stable")
        desktop = share / "applications/com.thisisgm.flea.desktop"
        good = desktop.read_text(encoding="utf-8").replace(
            "\nIcon=com.thisisgm.flea\n",
            f"\n{icon_mark}\nIcon={ok_icon}\n",
            1,
        )
        desktop.write_text(good, encoding="utf-8")
        self.release("0.4.5")
        up_unknown = self.install("--stable")
        self.assertIn(f"left {desktop} in place", up_unknown.stderr)
        self.assertEqual(desktop.read_text(encoding="utf-8"), good)

        sys_data = self.temp / "sys-data"
        (sys_data / "applications").mkdir(parents=True, exist_ok=True)
        (sys_data / "applications/folio.desktop").write_text(
            f"[Desktop Entry]\nName=Folio\nIcon={ok_icon}\n", encoding="utf-8"
        )
        up = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
        self.assertNotIn("left ", up.stderr)
        self.assertIn("\nIcon=com.thisisgm.flea\n", desktop.read_text(encoding="utf-8"))
        self.install("--uninstall", XDG_DATA_DIRS=str(sys_data))
        self.assertFalse(os.path.lexists(desktop))

    def test_65536_byte_padded_desktop_survives_upgrade_and_uninstall(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        share = Path(self.env["XDG_DATA_HOME"])
        base_tpl = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8")
        exec_delta = len(f"Exec={self.bin}/flea ") - len("Exec=flea ")

        def make_padded(comment_suffix):
            body = base_tpl.replace(
                "Comment=Fast, keyboard-first file manager",
                f"Comment=Fast, keyboard-first file manager ({comment_suffix})",
                1,
            )
            pad = 65536 - (len(body.encode("utf-8")) + exec_delta)
            self.assertGreater(pad, 2)
            return (body + "#" + ("x" * (pad - 2)) + "\n").encode("utf-8")

        self.server.release(STABLE, latest=True, extras=packaged(STABLE), desktop=make_padded("0.4.4"))
        self.seed_dock_record("folio")
        self.install("--stable")
        desktop = share / "applications/com.thisisgm.flea.desktop"
        base_on_disk = desktop.read_bytes()
        self.assertEqual(len(base_on_disk), 65536)

        marked = base_on_disk.decode("utf-8").replace(
            "\nIcon=com.thisisgm.flea\n",
            f"\n{icon_mark}\nIcon=folio\n",
            1,
        ).encode("utf-8")
        self.assertGreater(len(marked), 65536)
        desktop.write_bytes(marked)

        self.server.release("0.4.5", latest=True, extras=packaged("0.4.5"), desktop=make_padded("0.4.5"))
        up = self.install("--stable")
        self.assertNotIn("left ", up.stderr)
        after = desktop.read_text(encoding="utf-8")
        self.assertIn("Comment=Fast, keyboard-first file manager (0.4.5)\n", after)
        self.assertNotIn(icon_mark, after)
        self.assertIn("\nIcon=com.thisisgm.flea\n", after)
        self.assertEqual(len(after.encode("utf-8")), 65536)
        manifest = json.loads((self.data / "desktop-files.json").read_text(encoding="utf-8"))
        self.assertEqual(manifest["applications/com.thisisgm.flea.desktop"], hashlib.sha256(after.encode("utf-8")).hexdigest())
        self.install("--uninstall")
        self.assertFalse(os.path.lexists(desktop))

    def test_oversized_rewritten_desktop_and_failed_override_preserve_previous(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        share = Path(self.env["XDG_DATA_HOME"])
        base_tpl = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8")
        exec_delta = len(f"Exec={self.bin}/flea ") - len("Exec=flea ")

        def make_sized(comment_suffix, final_size):
            body = base_tpl.replace(
                "Comment=Fast, keyboard-first file manager",
                f"Comment=Fast, keyboard-first file manager ({comment_suffix})",
                1,
            )
            pad = final_size - (len(body.encode("utf-8")) + exec_delta)
            self.assertGreater(pad, 2)
            return (body + "#" + ("x" * (pad - 2)) + "\n").encode("utf-8")

        self.release(STABLE)
        self.seed_dock_record("folio")
        self.install("--stable")
        desktop = share / "applications/com.thisisgm.flea.desktop"
        marked = desktop.read_text(encoding="utf-8").replace(
            "\nIcon=com.thisisgm.flea\n",
            f"\n{icon_mark}\nIcon=folio\n",
            1,
        ).encode("utf-8")
        desktop.write_bytes(marked)
        prev_digest = json.loads((self.data / "desktop-files.json").read_text(encoding="utf-8"))[
            "applications/com.thisisgm.flea.desktop"
        ]

        for ver, size in [("0.4.5", 65537), ("0.4.6", 66049)]:
            self.server.release(ver, latest=True, extras=packaged(ver), desktop=make_sized(ver, size))
            up = self.install("--stable")
            self.assertIn("exceeds 65536 bytes", up.stderr, f"{ver}/{size}")
            self.assertEqual(desktop.read_bytes(), marked, f"{ver}/{size}")
            manifest = json.loads((self.data / "desktop-files.json").read_text(encoding="utf-8"))
            self.assertEqual(manifest["applications/com.thisisgm.flea.desktop"], prev_digest, f"{ver}/{size}")

        # Uninstall still recognizes the preserved desktop + digest cleanly.
        un = self.install("--uninstall")
        self.assertNotIn("left ", un.stderr)
        self.assertFalse(os.path.lexists(desktop))
        self.assertFalse(os.path.lexists(self.data / "desktop-files.json"))

    def test_concurrent_user_desktop_edit_during_upgrade_is_preserved(self):
        self.release(STABLE)
        share = Path(self.env["XDG_DATA_HOME"])
        self.install("--stable")
        desktop = share / "applications/com.thisisgm.flea.desktop"
        orig_owned = desktop.read_bytes()

        script = (PACKAGING / "install.sh").read_text(encoding="utf-8")
        start = script.index("desktop_files() {\n")
        body_start = script.index("<<'PY'\n", start) + len("<<'PY'\n")
        body_end = script.index("\nPY\n", body_start)
        desktop_files_py = script[body_start:body_end]

        pkg_new = self.temp / "pkg-0.4.5"
        pkg_new.mkdir()
        for name in SHIPPED:
            if name == "com.thisisgm.flea.desktop":
                src_text = (PACKAGING / name).read_text(encoding="utf-8").replace(
                    "Name=Flea\n", "Name=Flea New\n", 1
                )
                (pkg_new / name).write_text(src_text, encoding="utf-8")
            else:
                (pkg_new / name).write_bytes((PACKAGING / name).read_bytes())

        def run_with_edit_hook(trigger_kind, edited_name):
            edited_text = orig_owned.decode("utf-8").replace("Name=Flea\n", f"Name={edited_name}\n", 1)
            harness = (
                "import os, sys\n"
                f"trigger_kind = {trigger_kind!r}\n"
                f"pkg_desktop = {str(pkg_new / 'com.thisisgm.flea.desktop')!r}\n"
                f"target_desktop = {str(desktop)!r}\n"
                f"edited_bytes = {edited_text.encode('utf-8')!r}\n"
                "fired = [False]\n"
                "def hook(event, args):\n"
                "    if fired[0]:\n"
                "        return\n"
                "    if trigger_kind == 'packaged_open' and event == 'open' and args and str(args[0]) == pkg_desktop:\n"
                "        fired[0] = True\n"
                "        tmp = target_desktop + '.user-edit'\n"
                "        fd = os.open(tmp, os.O_CREAT | os.O_WRONLY | os.O_TRUNC, 0o644)\n"
                "        os.write(fd, edited_bytes)\n"
                "        os.close(fd)\n"
                "        os.replace(tmp, target_desktop)\n"
                "    elif trigger_kind == 'before_replace' and event == 'os.chmod' and args:\n"
                "        p = str(args[0])\n"
                "        if os.path.basename(p).startswith('.com.thisisgm.flea.desktop.'):\n"
                "            fired[0] = True\n"
                "            tmp = target_desktop + '.user-edit'\n"
                "            fd = os.open(tmp, os.O_CREAT | os.O_WRONLY | os.O_TRUNC, 0o644)\n"
                "            os.write(fd, edited_bytes)\n"
                "            os.close(fd)\n"
                "            os.replace(tmp, target_desktop)\n"
                "sys.addaudithook(hook)\n"
                "sys.argv = ['desktop_files', 'install', "
                f"{str(share)!r}, {str(self.data)!r}, {str(pkg_new)!r}, {str(self.bin)!r}, {str(self.current)!r}]\n"
                f"exec({desktop_files_py!r}, {{'__name__': '__main__'}})\n"
                "assert fired[0], 'audit hook did not fire'\n"
            )
            return subprocess.run(
                [sys.executable, "-I", "-c", harness],
                env=self.env,
                capture_output=True,
                text=True,
                timeout=15,
            )

        # Case 1: user saves personal edit right when packaged desktop opens.
        res1 = run_with_edit_hook("packaged_open", "My personal Flea")
        self.assertEqual(res1.returncode, 0, res1.stderr)
        self.assertIn(f"left {desktop} in place", res1.stderr)
        self.assertIn("Name=My personal Flea\n", desktop.read_text(encoding="utf-8"))
        self.assertNotIn("Name=Flea New\n", desktop.read_text(encoding="utf-8"))

        # Case 2: user saves personal edit after snapshot and right before os.replace.
        desktop.write_bytes(orig_owned)
        res2 = run_with_edit_hook("before_replace", "My personal Flea Late")
        self.assertEqual(res2.returncode, 0, res2.stderr)
        self.assertIn(f"left {desktop} in place", res2.stderr)
        self.assertIn("Name=My personal Flea Late\n", desktop.read_text(encoding="utf-8"))
        self.assertNotIn("Name=Flea New\n", desktop.read_text(encoding="utf-8"))
        self.assertEqual(list(desktop.parent.glob(".com.thisisgm.flea.desktop.*.tmp")), [])

    def test_same_size_same_metadata_in_place_edit_preserved_on_upgrade_and_uninstall(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = share / "applications/com.thisisgm.flea.desktop"
        script_text = (PACKAGING / "install.sh").read_text(encoding="utf-8")
        marker = 'desktop_files() {\n    python3 -I - "$1" "$data_parent" "$data_dir" "${2:-}" "$bin_dir" "$current" <<\'PY\'\n'
        start = script_text.index(marker) + len(marker)
        end = script_text.index("\nPY\n}", start)
        desktop_files_py = script_text[start:end]
        self.release(STABLE)

        for op_mode in ("install", "remove"):
            self.seed_dock_record("folio")
            desktop.unlink(missing_ok=True)
            self.install("--stable")
            orig_base = desktop.read_text(encoding="utf-8")
            self.assertIn("Name=Flea\n", orig_base)
            marked = orig_base.replace("\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1)
            edited = marked.replace("Name=Flea\n", "Name=Mine\n", 1)
            self.assertEqual(len(marked.encode("utf-8")), len(edited.encode("utf-8")))
            desktop.write_text(marked, encoding="utf-8")

            pkg_new = self.temp / f"pkg-same-meta-{op_mode}"
            pkg_new.mkdir(exist_ok=True)
            for name in SHIPPED:
                if name == "com.thisisgm.flea.desktop":
                    src_text = (PACKAGING / name).read_text(encoding="utf-8").replace(
                        "Name=Flea\n", "Name=Flea New\n", 1
                    )
                    (pkg_new / name).write_text(src_text, encoding="utf-8")
                else:
                    (pkg_new / name).write_bytes((PACKAGING / name).read_bytes())

            # Intercept sha256 right after inspect_owned hashes the marked bytes and overwrite
            # the same real inode in place with identical byte length while holding only
            # st_mtime_ns and st_ctime_ns constant for that inode so all five identity fields
            # match (deterministically exercising a same-tick ext4/tmpfs write).
            harness = (
                "import hashlib, os, sys\n"
                "from pathlib import Path\n"
                f"target_desktop = {str(desktop)!r}\n"
                f"marked_bytes = {marked.encode('utf-8')!r}\n"
                f"edited_bytes = {edited.encode('utf-8')!r}\n"
                "real_lstat = os.lstat\n"
                "real_fstat = os.fstat\n"
                "st_init = real_lstat(target_desktop)\n"
                "target_dev_ino = (st_init.st_dev, st_init.st_ino)\n"
                "pinned_mtime_ns = st_init.st_mtime_ns\n"
                "pinned_ctime_ns = st_init.st_ctime_ns\n"
                "class SameTickStat:\n"
                "    def __init__(self, st):\n"
                "        self._st = st\n"
                "        self.st_mtime_ns = pinned_mtime_ns\n"
                "        self.st_ctime_ns = pinned_ctime_ns\n"
                "    def __getattr__(self, name):\n"
                "        return getattr(self._st, name)\n"
                "def pin_stat(st):\n"
                "    if (st.st_dev, st.st_ino) == target_dev_ino:\n"
                "        return SameTickStat(st)\n"
                "    return st\n"
                "os.lstat = lambda p, *a, **kw: pin_stat(real_lstat(p, *a, **kw))\n"
                "os.fstat = lambda fd: pin_stat(real_fstat(fd))\n"
                "def ident(st):\n"
                "    return (st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns, st.st_ctime_ns)\n"
                "real_sha256 = hashlib.sha256\n"
                "fired = [False]\n"
                "def wrapped_sha256(data=b''):\n"
                "    h = real_sha256(data)\n"
                "    if not fired[0] and data == marked_bytes:\n"
                "        fired[0] = True\n"
                "        before_id = ident(os.lstat(target_desktop))\n"
                "        fd = os.open(target_desktop, os.O_WRONLY)\n"
                "        try:\n"
                "            written = os.write(fd, edited_bytes)\n"
                "            assert written == len(edited_bytes), written\n"
                "        finally:\n"
                "            os.close(fd)\n"
                "        after_id = ident(os.lstat(target_desktop))\n"
                "        assert after_id == before_id, (before_id, after_id)\n"
                "        on_disk = Path(target_desktop).read_bytes()\n"
                "        assert on_disk == edited_bytes and on_disk != marked_bytes\n"
                "    return h\n"
                "hashlib.sha256 = wrapped_sha256\n"
                f"sys.argv = ['desktop_files', {op_mode!r}, "
                f"{str(share)!r}, {str(self.data)!r}, {str(pkg_new) if op_mode == 'install' else ''!r}, "
                f"{str(self.bin)!r}, {str(self.current)!r}]\n"
                f"exec({desktop_files_py!r}, {{'__name__': '__main__'}})\n"
                "assert fired[0], 'sha256 hook did not fire'\n"
            )
            res = subprocess.run(
                [sys.executable, "-I", "-c", harness],
                env=self.env,
                capture_output=True,
                text=True,
                timeout=15,
            )
            self.assertEqual(res.returncode, 0, f"{op_mode}: {res.stderr}")
            self.assertIn(f"left {desktop} in place, changed concurrently", res.stderr, op_mode)
            self.assertTrue(desktop.is_file(), f"{op_mode} deleted concurrently edited desktop")
            self.assertEqual(desktop.read_bytes(), edited.encode("utf-8"), op_mode)
            self.assertEqual(list(desktop.parent.glob(".com.thisisgm.flea.desktop.*.tmp")), [])

    def test_foreign_fifo_never_blocks_install_or_uninstall(self):
        self.release(STABLE)
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = share / "applications/com.thisisgm.flea.desktop"
        desktop.parent.mkdir(parents=True, exist_ok=True)
        os.mkfifo(desktop)
        service = share / "dbus-1/services/org.freedesktop.FileManager1.service"
        service.parent.mkdir(parents=True, exist_ok=True)
        os.mkfifo(service)

        # Install completes rapidly without blocking and leaves both FIFOs untouched.
        inst = self.install("--stable", timeout=5)
        self.assertIn(f"left {desktop} in place", inst.stderr)
        self.assertTrue(stat.S_ISFIFO(os.lstat(desktop).st_mode))
        self.assertTrue(stat.S_ISFIFO(os.lstat(service).st_mode))

        # Uninstall with manifest present completes rapidly and leaves FIFOs untouched.
        un1 = self.install("--uninstall", timeout=5)
        self.assertEqual(un1.returncode, 0, un1.stderr)
        self.assertTrue(stat.S_ISFIFO(os.lstat(desktop).st_mode))
        self.assertTrue(stat.S_ISFIFO(os.lstat(service).st_mode))

        # Uninstall with data/flea present and NO manifest also completes rapidly and leaves FIFOs untouched.
        self.data.mkdir(parents=True, exist_ok=True)
        self.assertFalse(os.path.lexists(self.data / "desktop-files.json"))
        un2 = self.install("--uninstall", timeout=5)
        self.assertEqual(un2.returncode, 0, un2.stderr)
        self.assertTrue(stat.S_ISFIFO(os.lstat(desktop).st_mode))
        self.assertTrue(stat.S_ISFIFO(os.lstat(service).st_mode))

    def test_flock_on_data_dir_serializes_upgrade_with_undo_and_claim(self):
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = share / "applications/com.thisisgm.flea.desktop"
        installer = PACKAGING / "install.sh"

        def wait_until_child_blocks_in_flock(pid):
            deadline = time.monotonic() + 5.0
            while time.monotonic() < deadline:
                for entry in os.listdir("/proc"):
                    if not entry.isdigit():
                        continue
                    try:
                        stat_fields = Path(f"/proc/{entry}/stat").read_text().rsplit(")", 1)[1].split()
                        ppid = int(stat_fields[1])
                        comm = Path(f"/proc/{entry}/comm").read_text().strip()
                    except OSError:
                        continue
                    if ppid == pid and comm == "flock":
                        return
                time.sleep(0.01)
            self.fail(f"installer pid {pid} did not reach flock before timeout")

        # 1. Upgrade vs undo barrier: undo restores base while holding flock, upgrade never puts override back.
        self.release(STABLE)
        self.seed_dock_record("folio")
        self.install("--stable")
        original = desktop.read_text(encoding="utf-8")
        overridden = original.replace("\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1)
        desktop.write_text(overridden, encoding="utf-8")
        upgraded_src = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8").replace(
            "Comment=Fast, keyboard-first file manager",
            "Comment=Fast, keyboard-first file manager (0.4.5)",
            1,
        ).encode("utf-8")
        self.server.release("0.4.5", latest=True, extras=packaged("0.4.5"), desktop=upgraded_src)
        lock_fd = os.open(self.data, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_EX)
            proc = subprocess.Popen(
                ["bash", str(installer), "--stable"],
                env=self.env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            wait_until_child_blocks_in_flock(proc.pid)
            self.assertEqual(desktop.read_text(encoding="utf-8"), overridden)
            desktop.write_text(original, encoding="utf-8")
        finally:
            fcntl.flock(lock_fd, fcntl.LOCK_UN)
            os.close(lock_fd)
        _, stderr = proc.communicate(timeout=30)
        self.assertEqual(proc.returncode, 0, stderr)
        after_undo = desktop.read_text(encoding="utf-8")
        self.assertIn("Comment=Fast, keyboard-first file manager (0.4.5)\n", after_undo)
        self.assertNotIn(icon_mark, after_undo)
        self.assertIn("\nIcon=com.thisisgm.flea\n", after_undo)

        # 2. Upgrade vs legacy-override barrier: concurrent write while holding flock migrates cleanly.
        upgraded_src_2 = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8").replace(
            "Comment=Fast, keyboard-first file manager",
            "Comment=Fast, keyboard-first file manager (0.4.6)",
            1,
        ).encode("utf-8")
        self.server.release("0.4.6", latest=True, extras=packaged("0.4.6"), desktop=upgraded_src_2)
        lock_fd = os.open(self.data, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_EX)
            proc = subprocess.Popen(
                ["bash", str(installer), "--stable"],
                env=self.env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            wait_until_child_blocks_in_flock(proc.pid)
            claimed = after_undo.replace("\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon=folio\n", 1)
            desktop.write_text(claimed, encoding="utf-8")
        finally:
            fcntl.flock(lock_fd, fcntl.LOCK_UN)
            os.close(lock_fd)
        _, stderr = proc.communicate(timeout=30)
        self.assertEqual(proc.returncode, 0, stderr)
        after_claim = desktop.read_text(encoding="utf-8")
        self.assertIn("Comment=Fast, keyboard-first file manager (0.4.6)\n", after_claim)
        self.assertNotIn(icon_mark, after_claim)
        self.assertIn("\nIcon=com.thisisgm.flea\n", after_claim)

    def test_uninstall_only_removes_this_installs_marked_desktop_override(self):
        mark = "# Written by `flea --default`; `flea --default off` removes it."
        legacy_mark = "# Written by flea --default to keep Omarchy's dock icon."
        self.release()
        prefix = self.temp / "flea prefix"
        share = prefix / "share"
        current = share / "flea/current"
        pkg_text = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8")

        def make_route_a(header, exec_bin, icon="folio", name="Flea"):
            body = pkg_text.replace("Exec=flea ", f"Exec={exec_bin} ", 1).replace(
                "\nIcon=com.thisisgm.flea\n", f"\nIcon={icon}\n", 1
            ).replace("Name=Flea\n", f"Name={name}\n", 1)
            return f"{header}\n{body}"

        cases = [
            (
                "foreign",
                pkg_text.replace("Exec=flea ", f'Exec="{current}/bin/flea" ', 1).replace(
                    "\nIcon=com.thisisgm.flea\n", "\nIcon=folio\n", 1
                ),
                False,
            ),
            (
                "other-install",
                make_route_a(mark, "/other/flea/current/bin/flea"),
                False,
            ),
            (
                "own-current",
                make_route_a(mark, f'"{current}/bin/flea"'),
                True,
            ),
            (
                "own-launcher",
                make_route_a(mark, f'"{prefix}/bin/flea"'),
                True,
            ),
            (
                "own-legacy-mark",
                make_route_a(legacy_mark, f'"{prefix}/bin/flea"'),
                True,
            ),
            (
                "own-legacy-mark-edited-name",
                make_route_a(legacy_mark, f'"{prefix}/bin/flea"', name="My Flea"),
                False,
            ),
            (
                "own-default-mark-edited-name",
                make_route_a(mark, f'"{prefix}/bin/flea"', name="My Flea"),
                False,
            ),
            (
                "own-legacy-mark-custom-icon",
                make_route_a(legacy_mark, f'"{prefix}/bin/flea"', icon="my-custom-icon"),
                False,
            ),
            (
                "oversized-foreign",
                b"[Desktop Entry]\nName=Huge\n#" + (b"x" * 70000) + b"\n",
                False,
            ),
            (
                "non-utf8-foreign",
                b"[Desktop Entry]\nName=\xff\xfeFlea\nIcon=custom\n",
                False,
            ),
        ]
        user_share = Path(self.env["XDG_DATA_HOME"])
        self.seed_dock_record("folio")
        for label, payload, removed in cases:
            self.install("--prefix", str(prefix))
            override = user_share / "applications/com.thisisgm.flea.desktop"
            override.parent.mkdir(parents=True, exist_ok=True)
            raw = payload.encode("utf-8") if isinstance(payload, str) else payload
            override.write_bytes(raw)
            self.install("--uninstall", "--prefix", str(prefix))
            if removed:
                self.assertFalse(os.path.lexists(override), label)
                self.assertFalse(override.parent.exists(), label)
            else:
                self.assertEqual(override.read_bytes(), raw, label)
                override.unlink()

    def test_other_file_manager_icon_and_missing_dock_record_preserve_user_edits(self):
        mark = "# Written by `flea --default`; `flea --default off` removes it."
        legacy_mark = "# Written by flea --default to keep Omarchy's dock icon."
        icon_mark = "# Icon set by `flea --default`; `flea --default off` restores it."
        sys_data = self.temp / "sys-managers"
        (sys_data / "applications").mkdir(parents=True, exist_ok=True)
        (sys_data / "applications/folio.desktop").write_text(
            "[Desktop Entry]\nName=Folio\nIcon=folio\n", encoding="utf-8"
        )
        (sys_data / "applications/org.gnome.Nautilus.desktop").write_text(
            "[Desktop Entry]\nName=Files\nIcon=custom-nautilus-art\n", encoding="utf-8"
        )
        share = Path(self.env["XDG_DATA_HOME"])
        desktop = share / "applications/com.thisisgm.flea.desktop"

        # 1. Route B: default-dock.txt records folio; other manager icons or system-file-manager are user edits.
        for bad_icon in ("custom-nautilus-art", "org.gnome.Nautilus", "system-file-manager"):
            self.release(STABLE)
            self.seed_dock_record("folio")
            self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            edited = desktop.read_text(encoding="utf-8").replace(
                "\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon={bad_icon}\n", 1
            )
            desktop.write_text(edited, encoding="utf-8")

            self.release("0.4.5")
            up = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            self.assertIn(f"left {desktop} in place", up.stderr, f"route-b upgrade {bad_icon}")
            self.assertEqual(desktop.read_text(encoding="utf-8"), edited, f"route-b upgrade {bad_icon}")

            un = self.install("--uninstall", XDG_DATA_DIRS=str(sys_data))
            self.assertIn(f"left {desktop} in place", un.stderr, f"route-b uninstall {bad_icon}")
            self.assertEqual(desktop.read_text(encoding="utf-8"), edited, f"route-b uninstall {bad_icon}")
            desktop.unlink()

        # 2. Route A (both leading marks): other manager icon or system-file-manager preserved on install & uninstall.
        pkg_text = (PACKAGING / "com.thisisgm.flea.desktop").read_text(encoding="utf-8")
        prefix = self.temp / "prefix-managers"
        for header in (mark, legacy_mark):
            for bad_icon in ("custom-nautilus-art", "org.gnome.Nautilus", "system-file-manager"):
                self.release(STABLE)
                self.seed_dock_record("folio")
                self.install("--prefix", str(prefix), XDG_DATA_DIRS=str(sys_data))
                route_a = f"{header}\n" + pkg_text.replace(
                    "Exec=flea ", f"Exec={prefix}/bin/flea ", 1
                ).replace("\nIcon=com.thisisgm.flea\n", f"\nIcon={bad_icon}\n", 1)
                desktop.parent.mkdir(parents=True, exist_ok=True)
                desktop.write_text(route_a, encoding="utf-8")
                inst_a = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
                self.assertIn(f"left {desktop} in place, Flea did not write it", inst_a.stderr, f"route-a install {bad_icon}")
                self.assertNotIn("run `flea --default off`", inst_a.stderr, f"route-a install {bad_icon}")
                self.assertEqual(desktop.read_text(encoding="utf-8"), route_a, f"route-a install {bad_icon}")
                un_def = self.install("--uninstall", XDG_DATA_DIRS=str(sys_data))
                self.assertEqual(un_def.returncode, 0, un_def.stderr)
                self.assertEqual(desktop.read_text(encoding="utf-8"), route_a, f"route-a uninstall default {bad_icon}")
                un = self.install("--uninstall", "--prefix", str(prefix), XDG_DATA_DIRS=str(sys_data))
                self.assertEqual(un.returncode, 0, un.stderr)
                self.assertEqual(desktop.read_text(encoding="utf-8"), route_a, f"route-a {bad_icon}")
                desktop.unlink()

        # 3. Missing, 0.7.0+ legacy-icon=none, or ambiguous (pending-copin) default-dock.txt preserves Route A & B untouched.
        for label, record_text in (
            ("missing", None),
            ("legacy-icon-none-folio", f"{mark}\nfolio\nlegacy-icon=none\n"),
            ("legacy-icon-none-nautilus", f"{mark}\norg.gnome.Nautilus\nlegacy-icon=none\n"),
            ("pending-copin", f"{mark}\nfolio\npending-copin {'a' * 64} org.gnome.Nautilus\n"),
            ("invalid", "garbage\n"),
        ):
            icon_val = "custom-nautilus-art" if "nautilus" in label else "folio"
            # Route B preservation across upgrade and uninstall.
            self.release(STABLE)
            rec = self.seed_dock_record("folio")
            self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            overridden = desktop.read_text(encoding="utf-8").replace(
                "\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon={icon_val}\n", 1
            )
            desktop.write_text(overridden, encoding="utf-8")
            if record_text is None:
                rec.unlink()
            else:
                rec.write_text(record_text, encoding="utf-8")
            self.release("0.4.5")
            up = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            self.assertIn(f"left {desktop} in place", up.stderr, f"dock-record route-b {label}")
            self.assertEqual(desktop.read_text(encoding="utf-8"), overridden, label)
            un = self.install("--uninstall", XDG_DATA_DIRS=str(sys_data))
            self.assertIn(f"left {desktop} in place", un.stderr, f"dock-record route-b uninstall {label}")
            self.assertEqual(desktop.read_text(encoding="utf-8"), overridden, label)
            desktop.unlink()

            # Route A (both leading marks) preservation across install and uninstall.
            for header in (mark, legacy_mark):
                self.release(STABLE)
                rec = self.seed_dock_record("folio")
                self.install("--prefix", str(prefix), XDG_DATA_DIRS=str(sys_data))
                route_a = f"{header}\n" + pkg_text.replace(
                    "Exec=flea ", f"Exec={prefix}/bin/flea ", 1
                ).replace("\nIcon=com.thisisgm.flea\n", f"\nIcon={icon_val}\n", 1)
                desktop.parent.mkdir(parents=True, exist_ok=True)
                desktop.write_text(route_a, encoding="utf-8")
                if record_text is None:
                    rec.unlink()
                else:
                    rec.write_text(record_text, encoding="utf-8")
                inst_a = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
                self.assertIn(f"left {desktop} in place, Flea did not write it", inst_a.stderr, f"dock-record route-a {label}")
                self.assertNotIn("run `flea --default off`", inst_a.stderr, f"dock-record route-a {label}")
                self.assertEqual(desktop.read_text(encoding="utf-8"), route_a, f"dock-record route-a {label}")
                self.install("--uninstall", XDG_DATA_DIRS=str(sys_data))
                self.assertEqual(desktop.read_text(encoding="utf-8"), route_a, f"dock-record route-a uninstall default {label}")
                self.install("--uninstall", "--prefix", str(prefix), XDG_DATA_DIRS=str(sys_data))
                self.assertEqual(desktop.read_text(encoding="utf-8"), route_a, f"dock-record route-a uninstall prefix {label}")
                desktop.unlink()

        # 4. Positive controls: exact recorded manager icon migrates cleanly for folio.desktop and Nautilus.
        for manager, expected_icon in (("folio.desktop", "folio"), ("org.gnome.Nautilus", "custom-nautilus-art")):
            self.release(STABLE)
            self.seed_dock_record(manager)
            self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            overridden = desktop.read_text(encoding="utf-8").replace(
                "\nIcon=com.thisisgm.flea\n", f"\n{icon_mark}\nIcon={expected_icon}\n", 1
            )
            desktop.write_text(overridden, encoding="utf-8")
            self.release("0.4.5")
            up = self.install("--stable", XDG_DATA_DIRS=str(sys_data))
            self.assertNotIn("left ", up.stderr, manager)
            self.assertIn("\nIcon=com.thisisgm.flea\n", desktop.read_text(encoding="utf-8"), manager)
            self.install("--uninstall", XDG_DATA_DIRS=str(sys_data))
            self.assertFalse(os.path.lexists(desktop), manager)

    def test_uninstall_only_removes_this_installs_filemanager1_override(self):
        mark = "# Written by `flea --default`; `flea --default off` removes it."
        self.release()
        prefix = self.temp / "flea prefix"
        share = prefix / "share"
        current = share / "flea/current"
        own_exec = f'"{current}/lib/flea/flea-filemanager1"'
        cases = [
            ("foreign", f"[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec={current}/lib/flea/flea-filemanager1\n", False),
            ("other-install", f"{mark}\n[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/other/flea/current/lib/flea/flea-filemanager1\n", False),
            ("own", f"{mark}\n[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec={own_exec}\n", True),
        ]
        for label, text, removed in cases:
            self.install("--prefix", str(prefix))
            for root in (share, Path(self.env["XDG_DATA_HOME"])):
                service = root / "dbus-1/services/org.freedesktop.FileManager1.service"
                service.parent.mkdir(parents=True, exist_ok=True)
                service.write_text(text)
            self.install("--uninstall", "--prefix", str(prefix))
            for root in (share, Path(self.env["XDG_DATA_HOME"])):
                service = root / "dbus-1/services/org.freedesktop.FileManager1.service"
                if removed:
                    self.assertFalse(os.path.lexists(service), f"{label} in {root}")
                    self.assertFalse(service.parent.exists(), f"{label} in {root}")
                else:
                    self.assertEqual(service.read_text(), text, f"{label} in {root}")

    def test_planted_temp_symlinks_are_never_followed_during_install(self):
        self.release()
        share = Path(self.env["XDG_DATA_HOME"])
        victim = share.parent / "victim.txt"
        victim.write_text("untouched")
        (share / "applications").mkdir(parents=True, exist_ok=True)
        (share / "flea").mkdir(parents=True, exist_ok=True)
        (share / "applications/.com.thisisgm.flea.desktop.flea-install").symlink_to(victim)
        (share / "flea/desktop-files.json.tmp").symlink_to(victim)
        self.install("--stable")
        self.assertEqual(victim.read_text(), "untouched")
        desktop = share / "applications/com.thisisgm.flea.desktop"
        self.assertTrue(desktop.is_file() and not desktop.is_symlink())
        manifest = share / "flea/desktop-files.json"
        self.assertTrue(manifest.is_file() and not manifest.is_symlink())

    def test_omarchy_icon_symlinks_survive_upgrade_and_clean_up_on_uninstall(self):
        self.release(STABLE)
        share = Path(self.env["XDG_DATA_HOME"])
        self.install("--stable")
        hicolor = share / "icons/hicolor/scalable/apps"
        omarchy_current = Path(self.env["HOME"]) / ".local/state/omarchy/current/icons"
        omarchy_current.mkdir(parents=True, exist_ok=True)
        icon_link = hicolor / "com.thisisgm.flea.svg"
        logo_link = hicolor / "com.thisisgm.flea-logo.svg"
        for name, path in (("com.thisisgm.flea.svg", icon_link), ("com.thisisgm.flea-logo.svg", logo_link)):
            rendered = omarchy_current / name
            rendered.write_text("<svg/>\n", encoding="utf-8")
            path.unlink()
            path.symlink_to(rendered)

        # Upgrade preserves Omarchy's active symlinks without clobbering or warning, and updates both manifest digests.
        upgraded_icon = (PACKAGING / "com.thisisgm.flea.svg").read_bytes() + b"<!-- 0.4.5 icon -->\n"
        upgraded_logo = (PACKAGING / "com.thisisgm.flea-logo.svg").read_bytes() + b"<!-- 0.4.5 logo -->\n"
        self.assertNotEqual(upgraded_icon, (PACKAGING / "com.thisisgm.flea.svg").read_bytes())
        self.assertNotEqual(upgraded_logo, (PACKAGING / "com.thisisgm.flea-logo.svg").read_bytes())
        self.release(
            "0.4.5",
            overrides={
                "com.thisisgm.flea.svg": upgraded_icon,
                "com.thisisgm.flea-logo.svg": upgraded_logo,
            },
        )
        up = self.install("--stable")
        self.assertNotIn("left ", up.stderr)
        self.assertTrue(icon_link.is_symlink())
        self.assertTrue(logo_link.is_symlink())
        self.assertEqual(os.readlink(icon_link), str(omarchy_current / "com.thisisgm.flea.svg"))
        self.assertEqual(os.readlink(logo_link), str(omarchy_current / "com.thisisgm.flea-logo.svg"))
        manifest = json.loads((self.data / "desktop-files.json").read_text(encoding="utf-8"))
        self.assertEqual(
            manifest["icons/hicolor/scalable/apps/com.thisisgm.flea.svg"],
            hashlib.sha256(upgraded_icon).hexdigest(),
        )
        self.assertEqual(
            manifest["icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg"],
            hashlib.sha256(upgraded_logo).hexdigest(),
        )

        # Foreign symlink pointing elsewhere is NOT removed by uninstall, while Omarchy symlink IS cleaned up.
        foreign_target = self.temp / "my-custom-logo.svg"
        foreign_target.write_text("<svg/>\n", encoding="utf-8")
        logo_link.unlink()
        logo_link.symlink_to(foreign_target)
        un = self.install("--uninstall")
        self.assertFalse(os.path.lexists(icon_link), "Omarchy symlink cleaned on uninstall")
        self.assertTrue(logo_link.is_symlink(), "foreign icon symlink preserved on uninstall")
        self.assertIn(f"left {logo_link} in place", un.stderr)
        self.assertFalse(os.path.lexists(self.data / "desktop-files.json"))

    def test_parent_dir_traversal_symlink_treated_as_foreign_on_upgrade_and_uninstall(self):
        self.release(STABLE)
        share = Path(self.env["XDG_DATA_HOME"])
        self.install("--stable")
        hicolor = share / "icons/hicolor/scalable/apps"
        icon_link = hicolor / "com.thisisgm.flea.svg"
        current_dir = Path(self.env["HOME"]) / ".local/state/omarchy/current"
        current_dir.mkdir(parents=True, exist_ok=True)
        outside = self.temp / "outside"
        (outside / "subdir").mkdir(parents=True)
        (outside / "icons").mkdir(parents=True)
        outside_svg = outside / "icons/com.thisisgm.flea.svg"
        outside_svg.write_text("<svg><!-- outside --></svg>\n", encoding="utf-8")
        (current_dir / "alias").symlink_to(outside / "subdir")
        tricky_target = str(current_dir / "alias/../icons/com.thisisgm.flea.svg")
        icon_link.unlink()
        icon_link.symlink_to(tricky_target)

        # Upgrade must treat current/alias/../icons/... as foreign and leave it alone (not adopt/update).
        upgraded_icon = (PACKAGING / "com.thisisgm.flea.svg").read_bytes() + b"<!-- 0.4.5 -->\n"
        self.release("0.4.5", overrides={"com.thisisgm.flea.svg": upgraded_icon})
        up = self.install("--stable")
        self.assertIn(f"left {icon_link} in place, Flea did not write it", up.stderr)
        self.assertTrue(icon_link.is_symlink())
        self.assertEqual(os.readlink(icon_link), tricky_target)

        # Uninstall must also treat it as foreign and leave it in place.
        un = self.install("--uninstall")
        self.assertIn(f"left {icon_link} in place, Flea did not write it", un.stderr)
        self.assertTrue(icon_link.is_symlink())
        self.assertEqual(os.readlink(icon_link), tricky_target)

    def test_first_install_does_not_adopt_preexisting_omarchy_icon_symlink(self):
        self.release(STABLE)
        share = Path(self.env["XDG_DATA_HOME"])
        hicolor = share / "icons/hicolor/scalable/apps"
        hicolor.mkdir(parents=True, exist_ok=True)
        omarchy_current = Path(self.env["HOME"]) / ".local/state/omarchy/current/icons"
        omarchy_current.mkdir(parents=True, exist_ok=True)
        rendered = omarchy_current / "com.thisisgm.flea.svg"
        rendered.write_text("<svg/>\n", encoding="utf-8")
        preexisting = hicolor / "com.thisisgm.flea.svg"
        preexisting.symlink_to(rendered)

        # First install must leave pre-existing Omarchy symlink unowned (not recorded in desktop-files.json).
        inst = self.install("--stable")
        self.assertIn(f"left {preexisting} in place, Flea did not write it", inst.stderr)
        self.assertTrue(preexisting.is_symlink())
        self.assertEqual(os.readlink(preexisting), str(rendered))
        manifest = json.loads((self.data / "desktop-files.json").read_text(encoding="utf-8"))
        self.assertNotIn("icons/hicolor/scalable/apps/com.thisisgm.flea.svg", manifest)
        self.assertIn("icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg", manifest)

        # Uninstall must preserve the pre-existing unowned symlink while removing owned files.
        un = self.install("--uninstall")
        self.assertEqual(un.returncode, 0, un.stderr)
        self.assertTrue(preexisting.is_symlink(), "pre-existing symlink must survive uninstall")
        self.assertEqual(os.readlink(preexisting), str(rendered))
        self.assertFalse(os.path.lexists(hicolor / "com.thisisgm.flea-logo.svg"))
        self.assertFalse(os.path.lexists(self.data / "desktop-files.json"))

    def test_fifo_at_hicolor_icon_never_blocks_install_or_uninstall(self):
        self.release(STABLE)
        share = Path(self.env["XDG_DATA_HOME"])
        icon = share / "icons/hicolor/scalable/apps/com.thisisgm.flea.svg"
        icon.parent.mkdir(parents=True, exist_ok=True)
        os.mkfifo(icon)
        inst = self.install("--stable", timeout=5)
        self.assertIn(f"left {icon} in place", inst.stderr)
        self.assertTrue(stat.S_ISFIFO(os.lstat(icon).st_mode))
        un = self.install("--uninstall", timeout=5)
        self.assertEqual(un.returncode, 0, un.stderr)
        self.assertTrue(stat.S_ISFIFO(os.lstat(icon).st_mode))

    def test_nixos_loader_usable_rejects_stubs_and_non_loaders(self):
        script = (Path(__file__).resolve().parents[1] / "packaging/install.sh").read_text()
        start = script.index("nixos_loader_usable()")
        end = script.index("\n}\n", start) + 3
        root = self.temp / "nixos-loader"
        root.mkdir()
        system_nix_ld_dir = root / "system-nix-ld"
        function_source = script[start:end].replace(
            "/run/current-system/sw/share/nix-ld/lib", "${SYSTEM_NIX_LD_DIR}"
        )
        required_libs = (
            "libwayland-client.so.0",
            "libxkbcommon.so.0",
            "libxkbcommon-x11.so.0",
            "libxcb.so.1",
            "libfontconfig.so.1",
            "libvulkan.so.1",
        )
        stub_target = root / "abc-stub-ld"
        stub_target.write_text("#!/bin/sh\necho 'ld.so (GNU C Library) 2.41'\n")
        stub_target.chmod(0o755)
        stub_link = root / "stub-link"
        stub_link.symlink_to(stub_target)
        stub_text = root / "stub-text"
        stub_text.write_text(
            "#!/bin/sh\n# https://nix.dev/permalink/stub-ld\necho 'ld.so (GNU C Library) 2.41'\n"
        )
        stub_text.chmod(0o755)
        non_loader = root / "non-loader"
        non_loader.symlink_to("/bin/true")
        fake_glibc = root / "fake-ld.so"
        fake_glibc.write_text("#!/bin/sh\necho 'ld.so (GNU C Library) 2.41'\n")
        fake_glibc.chmod(0o755)
        nix_ld_dir = root / "nix-ld"
        nix_ld_dir.mkdir()
        nix_ld_loader = nix_ld_dir / "ld.so"
        nix_ld_loader.write_text("#!/bin/sh\nexit 1\n")
        nix_ld_loader.chmod(0o755)
        nix_ld_link = root / "nix-ld-link"
        nix_ld_link.symlink_to(nix_ld_loader)
        nix_ld_libs = root / "nix-ld-libs"
        nix_ld_libs.mkdir()
        for lib_name in required_libs:
            (nix_ld_libs / lib_name).write_bytes(b"")
        nix_ld_partial = root / "nix-ld-partial"
        nix_ld_partial.mkdir()
        for lib_name in required_libs[:-1]:
            (nix_ld_partial / lib_name).write_bytes(b"")

        def run_case(label, loader, extra_env, expect_ok):
            env = {k: v for k, v in os.environ.items() if k not in ("NIX_LD", "NIX_LD_LIBRARY_PATH")}
            env["SYSTEM_NIX_LD_DIR"] = str(system_nix_ld_dir)
            env.update(extra_env)
            res = subprocess.run(
                ["bash", "-c", function_source + '\nnixos_loader_usable "$1"', "_", str(loader)],
                capture_output=True,
                text=True,
                env=env,
                check=False,
            )
            self.assertEqual(res.returncode == 0, expect_ok, f"{label}: rc={res.returncode}")

        for label, loader, extra_env, expect_ok in [
            ("missing", root / "missing", {}, False),
            ("stub_symlink", stub_link, {}, False),
            ("stub_text", stub_text, {}, False),
            ("non_loader_symlink", non_loader, {}, False),
            ("real_banner", fake_glibc, {}, True),
            (
                "nix_ld_complete",
                nix_ld_link,
                {"NIX_LD": str(fake_glibc), "NIX_LD_LIBRARY_PATH": str(nix_ld_libs)},
                True,
            ),
            (
                "nix_ld_empty_lib_path",
                nix_ld_link,
                {"NIX_LD": str(fake_glibc), "NIX_LD_LIBRARY_PATH": ""},
                False,
            ),
            (
                "nix_ld_missing_vulkan",
                nix_ld_link,
                {"NIX_LD": str(fake_glibc), "NIX_LD_LIBRARY_PATH": str(nix_ld_partial)},
                False,
            ),
            (
                "nix_ld_unset_no_system_loader",
                nix_ld_link,
                {"NIX_LD": "", "NIX_LD_LIBRARY_PATH": str(nix_ld_libs)},
                False,
            ),
        ]:
            run_case(label, loader, extra_env, expect_ok)

        system_nix_ld_dir.mkdir()
        (system_nix_ld_dir / "ld.so").write_bytes(b"")
        for lib_name in required_libs:
            (system_nix_ld_dir / lib_name).write_bytes(b"")
        run_case("nix_ld_system_fallback_default_paths", nix_ld_link, {}, True)
        run_case("nix_ld_empty_loader_uses_default", nix_ld_link, {"NIX_LD": ""}, True)
        run_case(
            "nix_ld_stale_loader_no_fallback",
            nix_ld_link,
            {"NIX_LD": str(root / "missing-nix-ld")},
            False,
        )
        run_case(
            "nix_ld_exported_empty_lib_path_no_fallback",
            nix_ld_link,
            {"NIX_LD": str(fake_glibc), "NIX_LD_LIBRARY_PATH": ""},
            False,
        )
        run_case(
            "nix_ld_set_lib_path_replaces_default",
            nix_ld_link,
            {"NIX_LD": str(fake_glibc), "NIX_LD_LIBRARY_PATH": str(nix_ld_partial)},
            False,
        )
        (system_nix_ld_dir / "libfontconfig.so.1").unlink()
        run_case("nix_ld_system_fallback_missing_lib", nix_ld_link, {}, False)


if __name__ == "__main__":
    unittest.main(verbosity=2)
