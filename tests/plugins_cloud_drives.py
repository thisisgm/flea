"""Exercise isolated copies of every cloud place with only a fixture rclone on PATH."""
import json
import os
import unittest
import xml.etree.ElementTree as ET

if __package__:
    from .plugins_cloud_drive_fixture import DONE, EMPTY, HELLO, PLUGINS, PROVIDERS, READY, ROOT, exchange, settings
    from .plugins_cloud_drive_transfers import CloudDriveTransfers
else:
    from plugins_cloud_drive_fixture import DONE, EMPTY, HELLO, PLUGINS, PROVIDERS, READY, ROOT, exchange, settings
    from plugins_cloud_drive_transfers import CloudDriveTransfers


class CloudDrives(unittest.TestCase):
    def test_installed_tree_and_manifest(self):
        for folder, (label, _) in PROVIDERS.items():
            with self.subTest(folder=folder):
                root = PLUGINS / folder
                self.assertFalse(root.is_symlink())
                self.assertEqual({str(p.relative_to(root)) for p in root.rglob("*")},
                                 {"manifest.json", "mark.svg", "bin", "bin/run"})
                for path in root.rglob("*"):
                    self.assertFalse(path.is_symlink())
                    if path.name != "bin":
                        self.assertTrue(path.is_file())
                        self.assertTrue(path.read_bytes().isascii())
                        self.assertLessEqual(path.stat().st_size, 65536)
                self.assertTrue(os.access(root / "bin/run", os.X_OK))
                manifest = json.loads((root / "manifest.json").read_text())
                self.assertEqual(manifest["schemaVersion"], 1)
                self.assertEqual(manifest["id"], "example." + folder)
                self.assertEqual(manifest["name"], label)
                self.assertEqual(manifest["kinds"], ["place"])
                self.assertEqual(manifest["place"], {"label": label, "glyph": "cloud"})
                self.assertEqual(manifest["mark"], "mark.svg")
                self.assertEqual(manifest["entryPoints"], {"run": "bin/run"})
                self.assertCountEqual(manifest["access"], ["exec:rclone", "network", "selection", "write:selection"])
                expected = [("remote", "string", "")]
                if folder == "google-drive":
                    expected.append(("sharedWithMe", "boolean", False))
                if folder == "s3-b2":
                    expected.append(("bucket", "string", ""))
                self.assertEqual([(f["key"], f["type"], f["defaultValue"]) for f in manifest["schema"]], expected)

    def test_identical_engine(self):
        reference = (PLUGINS / "google-drive/bin/run").read_bytes().decode("ascii")
        self.assertIn("\nHEARTBEAT_SECONDS = 2\n", reference)
        for folder, (label, backends) in PROVIDERS.items():
            with self.subTest(folder=folder):
                expected = reference.replace('LABEL = "Google Drive"', f'LABEL = "{label}"')
                expected = expected.replace("BACKENDS = ('drive',)", f"BACKENDS = {backends!r}")
                self.assertIn(f'LABEL = "{label}"', expected)
                self.assertIn(f"BACKENDS = {backends!r}", expected)
                self.assertEqual((PLUGINS / folder / "bin/run").read_bytes(), expected.encode("ascii"))

    def test_self_contained_mask_paths(self):
        namespace = "{http://www.w3.org/2000/svg}"
        marks = set()
        for folder in PROVIDERS:
            with self.subTest(folder=folder):
                data = (PLUGINS / folder / "mark.svg").read_text()
                self.assertNotIn("<!", data)
                self.assertNotIn("<?", data)
                root = ET.fromstring(data)
                self.assertEqual(root.tag, namespace + "svg")
                self.assertEqual(root.attrib, {"viewBox": "0 0 24 24"})
                self.assertGreater(len(root), 0)
                for path in root:
                    self.assertEqual(path.tag, namespace + "path")
                    self.assertEqual(len(path), 0)
                    self.assertEqual(set(path.attrib), {"fill", "d"})
                    self.assertEqual(path.get("fill"), "currentColor")
                    self.assertRegex(path.get("d"), r"^M[0-9., MHVLCQAZmhvlcqaz-]+[Zz]$")
                shape = tuple(p.get("d") for p in root)
                self.assertNotIn(shape, marks)
                marks.add(shape)

    def test_rasterized_masks(self):
        try:
            import gi
            gi.require_version("GdkPixbuf", "2.0")
            from gi.repository import GdkPixbuf
        except (ImportError, ValueError):
            self.skipTest("GdkPixbuf bindings unavailable")
        if not any(fmt.get_name() == "svg" for fmt in GdkPixbuf.Pixbuf.get_formats()):
            self.skipTest("GdkPixbuf SVG loader unavailable")
        for folder in PROVIDERS:
            for size in (15, 24):
                with self.subTest(folder=folder, size=size):
                    image = GdkPixbuf.Pixbuf.new_from_file_at_scale(
                        str(PLUGINS / folder / "mark.svg"), size, size, False)
                    self.assertEqual((image.get_width(), image.get_height()), (size, size))
                    self.assertTrue(image.get_has_alpha())
                    pixels = image.get_pixels()
                    alpha = [pixels[y * image.get_rowstride() + x * 4 + 3]
                             for y in range(size) for x in range(size)]
                    self.assertGreater(alpha.count(255), size * size // 10)
                    self.assertGreater(alpha.count(0), size * size // 5)

    def test_discovery_override_cache_reset_cancel_and_eof(self):
        for folder, (label, backends) in PROVIDERS.items():
            for backend in backends:
                with self.subTest(folder=folder, backend=backend):
                    wrong = f"aaa: other {backend}\nabc: {backend}-extra\n-bad: {backend}\n"
                    replies, calls = exchange(folder, [
                        HELLO, ROOT, settings(remote="chosen:", sharedWithMe=True),
                        ROOT, settings(), ROOT, {"op": "cancel"}, ROOT,
                    ], remotes=wrong + f"z: {backend}\nBeta: {backend} files")
                    self.assertEqual(replies, [READY, EMPTY, DONE, EMPTY, DONE, EMPTY])
                    lists = [args for args in calls if args[0] == "lsjson"]
                    self.assertEqual([args[-1] for args in lists], ["Beta:", "chosen:", "Beta:"])
                    self.assertEqual("--drive-shared-with-me" in lists[1], folder == "google-drive")
                    self.assertEqual(sum(args[0] == "listremotes" for args in calls), 2)
                    replies, calls = exchange(folder, [HELLO, ROOT], remotes=wrong)
                    self.assertEqual(replies[-1]["op"], "error")
                    self.assertIn(label, replies[-1]["message"])
                    self.assertEqual(calls, [["listremotes", "--long"]])

    def test_webdav_vendor_preference_and_fallback(self):
        for vendor, fail, chosen in [("nextcloud", "", "work"), ("owncloud", "", "work"),
                                     ("other", "", "a"), ("other", "config", "a")]:
            with self.subTest(vendor=vendor, fail=fail):
                replies, calls = exchange("nextcloud", [HELLO, ROOT, ROOT],
                                          remotes="a: webdav\nwork: webdav\nx: drive",
                                          vendors={"work": vendor}, fail=fail)
                self.assertEqual(replies, [READY, EMPTY, EMPTY])
                self.assertEqual([c[-1] for c in calls[-2:]], [chosen + ":"] * 2)

    def test_bucket_change_and_invalid_scope(self):
        requests = [HELLO, settings(remote="work", bucket="my.data-1"), ROOT,
                    {"op": "list", "path": "//foo//bar/"}, settings(remote="work"), ROOT]
        replies, calls = exchange("s3-b2", requests)
        self.assertEqual(replies, [READY, DONE, EMPTY, EMPTY, DONE, EMPTY])
        self.assertEqual([c[-1] for c in calls], ["work:my.data-1", "work:my.data-1/foo/bar", "work:"])
        for bad in ["..", ".", "a/b", "/root", "a:b", "a\\b", "a\n", " ", True, None]:
            with self.subTest(bucket=bad):
                replies, calls = exchange("s3-b2", [{**HELLO, "settings": {"remote": "w", "bucket": bad}}, ROOT])
                self.assertEqual(replies[-1]["op"], "error")
                self.assertFalse(calls)

    def test_row_limit(self):
        for folder in PROVIDERS:
            with self.subTest(folder=folder):
                requests = [settings(remote="work"), ROOT]
                replies, _ = exchange(folder, requests, count=10000)
                self.assertEqual([e["name"] for e in replies[-1]["entries"]], list(map(str, range(10000))))
                replies, _ = exchange(folder, requests, count=10001)
                self.assertEqual(replies[-1]["op"], "error")
                self.assertIn("10,000", replies[-1]["message"])

    def test_refusals_and_recovery(self):
        for folder in PROVIDERS:
            with self.subTest(folder=folder):
                replies, calls = exchange(folder, [
                    HELLO, settings(remote="bad:/path"), ROOT, settings(remote="work"),
                    {"op": "list", "path": "/a/../b"},
                    {"op": "copy", "paths": ["/item"], "dest": "relative"},
                    {"op": "move", "paths": ["/item"], "dest": "/../other"},
                    {"op": "rename", "path": "/item", "to": "a/b"},
                    {"op": "delete", "paths": ["/item", "/"]},
                    ROOT, HELLO,
                ], fail="lsjson")
                self.assertEqual([r["op"] for r in replies], ["ready", "done", "error", "done"] + ["error"] * 6 + ["ready"])
                self.assertNotIn("private fixture detail", str(replies))
                self.assertEqual(calls, [["lsjson", "--no-mimetype", "--", "work:"]])



if __name__ == "__main__":
    unittest.main()
