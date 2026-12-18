"""Exercise isolated copies of every cloud place with only a fixture rclone on PATH."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import unittest
import xml.etree.ElementTree as ET

from plugins_examples import fixture

PLUGINS = Path(__file__).resolve().parents[1] / "examples/plugins"
PROVIDERS = {
    "google-drive": ("Google Drive", ("drive",)),
    "onedrive": ("OneDrive", ("onedrive",)),
    "dropbox": ("Dropbox", ("dropbox",)),
    "proton-drive": ("Proton Drive", ("protondrive",)),
    "nextcloud": ("Nextcloud", ("webdav",)),
    "icloud-drive": ("iCloud Drive", ("iclouddrive",)),
    "mega": ("MEGA", ("mega",)),
    "pcloud": ("pCloud", ("pcloud",)),
    "box": ("Box", ("box",)),
    "s3-b2": ("S3 & Backblaze B2", ("s3", "b2")),
}
HELLO = {"op": "hello", "protocolVersion": 1}
READY = {"op": "ready", "protocolVersion": 1}
DONE = {"op": "done"}
ROOT = {"op": "list", "path": "/"}
EMPTY = {"op": "list", "entries": []}
STUB = r'''#!/usr/bin/env python3
import json
from pathlib import Path
import sys
import time

args = sys.argv[1:]
with Path("calls").open("a") as log:
    print(json.dumps(args), file=log)
state = Path("state")
data = json.loads(state.read_text())
files = data.get("files", {})
command = args[0]
if command == data.get("fail"):
    print("private fixture detail", file=sys.stderr)
    sys.exit(7)
if command == "listremotes":
    assert args == ["listremotes", "--long"]
    print(data["remotes"])
elif command == "config":
    assert args[1] == "redacted"
    name = args[2].rstrip(":")
    print(f"[{name}]")
    print("vendor = " + data.get("vendors", {}).get(name, "other"))
else:
    paths = args[args.index("--") + 1:]
    source = paths[0]
    if command == "lsjson":
        if "--stat" in args:
            if source not in files:
                sys.exit(3)
            print(json.dumps({"IsDir": files[source], **data.get("meta", {})}))
        elif "count" in data:
            print(json.dumps([{"Name": str(i), "IsDir": False} for i in range(data["count"])]))
        else:
            print("[]")
    else:
        if data.get("slow"):
            time.sleep(2.2)
        if command in ("copyto", "moveto"):
            target = paths[1]
            if target.startswith("/"):
                Path(target).write_text("download")
            else:
                assert target not in files
                files[target] = files[source]
        else:
            assert command in ("deletefile", "purge")
        if command != "copyto":
            del files[source]
        state.write_text(json.dumps(data))
'''


def settings(**values):
    return {"op": "settings", "settings": values}


def exchange(folder, requests, **data):
    with fixture() as root:
        plugin = shutil.copytree(PLUGINS / folder, root / "installed")
        (root / "python3").symlink_to(sys.executable)
        stub = root / "rclone"
        stub.write_text(STUB)
        stub.chmod(0o755)
        (root / "state").write_text(json.dumps(data))
        for request in requests:
            if request.get("destinationLocal"):
                request["dest"] = str(root)
        result = subprocess.run(
            [plugin / "bin/run"], cwd=root, env={"PATH": str(root), "LC_ALL": "C"},
            input="".join(json.dumps(request) + "\n" for request in requests),
            text=True, capture_output=True, check=True, timeout=25,
        )
        if result.stderr:
            raise AssertionError(result.stderr)
        if any(r.get("destinationLocal") for r in requests):
            if (root / "file").read_text() != "download":
                raise AssertionError("Missing download")
        log = root / "calls"
        calls = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
        replies = [json.loads(line) for line in result.stdout.splitlines()]
        return replies, calls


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

    def test_move_download_without_provider_ids_requires_a_hash(self):
        for hashes in [{}, {"MD5": ""}, {"MD5": "5d41402abc4b2a76b9719d911017c592"}]:
            with self.subTest(hashes=hashes):
                replies, calls = exchange("nextcloud", [
                    settings(remote="work"),
                    {"op": "move", "paths": ["/file"], "destinationLocal": True},
                ], files={"work:file": False},
                    meta={"Size": 8, "ModTime": "2026-12-18T00:00:00Z", "Hashes": hashes})
                verified = bool(hashes.get("MD5"))
                self.assertEqual(replies[-1]["op"], "done" if verified else "error")
                self.assertEqual(any(call[0] == "deletefile" for call in calls), verified)

    def test_folder_moves_do_not_require_drive_shortcut_metadata(self):
        for folder in PROVIDERS.keys() - {"google-drive"}:
            with self.subTest(folder=folder):
                replies, calls = exchange(folder, [
                    settings(remote="work"),
                    {"op": "move", "paths": ["/dir"], "dest": "/out", "overwrite": True},
                ], files={"work:dir": True})
                self.assertEqual(replies[-1], DONE)
                self.assertEqual(calls, [["lsjson", "--stat", "--", "work:dir"],
                                         ["moveto", "--", "work:dir", "work:out/dir"],
                                         ["lsjson", "--stat", "--", "work:dir"]])

    def check_mutations(self, folder):
        prefix = "work:"
        config = {"remote": "work"}
        if folder == "s3-b2":
            config["bucket"] = "archive"
            prefix += "archive/"
        replies, calls = exchange(folder, [
            {**HELLO, "settings": config},
            {"op": "copy", "paths": ["/file"], "dest": "/dir"},
            {"op": "move", "paths": ["/dir/file"], "dest": "/out"},
            {"op": "rename", "path": "/out/file", "to": "new"},
            {"op": "delete", "paths": ["/out/new"]},
        ], files={prefix + "file": False}, slow=True)
        beat = {"op": "progress", "done": 0, "total": 1}
        complete = {"op": "progress", "done": 1, "total": 1, "message": "file"}
        # A stalled runner can send additional valid heartbeats.
        frames = []
        for frame in replies:
            if frame != beat or not frames or frames[-1] != beat:
                frames.append(frame)
        self.assertEqual(frames, [READY, beat, complete, DONE, beat, complete, DONE, beat, DONE, beat, DONE], folder)
        if folder != "google-drive":
            self.assertFalse(any(arg.startswith("--drive-") for call in calls for arg in call))
        changes = [[call[0], *call[call.index("--") + 1:]] for call in calls if call[0] != "lsjson"]
        self.assertEqual(changes, [
            ["copyto", prefix + "file", prefix + "dir/file"],
            ["moveto", prefix + "dir/file", prefix + "out/file"],
            ["moveto", prefix + "out/file", prefix + "out/new"],
            ["deletefile", prefix + "out/new"],
        ])

    def test_mutations_with_two_second_heartbeats(self):
        # Overlap the slow rclone fixtures so the suite waits for one set of heartbeats.
        with ThreadPoolExecutor(max_workers=len(PROVIDERS)) as pool:
            list(pool.map(self.check_mutations, PROVIDERS))


if __name__ == "__main__":
    unittest.main()
