"""Desktop entry, icons, metainfo, portal and D-Bus files from the Linux installer."""
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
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


def packaged(version, omit=()):
    members = []
    for name in SHIPPED:
        if name == "com.thisisgm.flea.desktop" or name in omit:
            continue
        payload = (PACKAGING / name).read_bytes()
        member = tarfile.TarInfo(f"flea-{version}-linux-{ARCH}/packaging/{name}")
        member.size = len(payload)
        member.mode = 0o644
        members.append((member, io.BytesIO(payload)))
    return members


class DesktopFilesTest(InstallerTestCase):
    def release(self, version=STABLE, omit=()):
        desktop = (PACKAGING / "com.thisisgm.flea.desktop").read_bytes()
        self.server.release(version, latest=True, extras=packaged(version, omit), desktop=desktop)

    def placed(self, share):
        return {name: share / folder / name for name, folder in SHIPPED.items()}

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
