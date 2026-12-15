"""Desktop entry, icons, metainfo, portal and D-Bus files from the Linux installer."""
import io
import os
from pathlib import Path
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


def packaged(version):
    members = []
    for name in SHIPPED:
        if name == "com.thisisgm.flea.desktop":
            continue
        payload = (PACKAGING / name).read_bytes()
        member = tarfile.TarInfo(f"flea-{version}-linux-{ARCH}/packaging/{name}")
        member.size = len(payload)
        member.mode = 0o644
        members.append((member, io.BytesIO(payload)))
    return members


class DesktopFilesTest(InstallerTestCase):
    def release(self):
        desktop = (PACKAGING / "com.thisisgm.flea.desktop").read_bytes()
        self.server.release(STABLE, latest=True, extras=packaged(STABLE), desktop=desktop)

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
        self.assertIn(f"Exec={self.bin}/flea --gui %f", desktop)
        self.assertIn("MimeType=inode/directory;", desktop)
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
        self.assertIn(f'Exec="{prefix}/bin/flea" --gui %f', desktop)
        service = share / "dbus-1/services/org.freedesktop.impl.portal.desktop.flea.service"
        self.assertIn(f'Exec="{share}/flea/current/lib/flea/flea-portal"', service.read_text().splitlines())
        self.install("--uninstall", "--prefix", str(prefix))
        self.assertEqual(sorted(path.name for path in share.rglob("*") if path.is_file()), [])


if __name__ == "__main__":
    unittest.main(verbosity=2)
