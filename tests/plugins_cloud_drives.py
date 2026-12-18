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

if __package__:
    from .plugins_examples import fixture
else:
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
    if command == "backend":
        assert args[:2] == ["backend", "features"]
        print(json.dumps(data.get("features", {})))
    elif command == "lsjson":
        if "--stat" in args:
            if data.get("bucket_stat") and files.get(source) is not False:
                print(json.dumps({"IsDir": True, "Name": "", "Path": "", "Size": -1}))
                sys.exit(0)
            if source not in files:
                sys.exit(3)
            print(json.dumps({"IsDir": files[source], **data.get("meta", {})}))
        elif "count" in data:
            print(json.dumps([{"Name": str(i), "IsDir": False} for i in range(data["count"])]))
        else:
            if data.get("listing_error") == "missing":
                sys.exit(3)
            if data.get("listing_error") == "partial":
                print("incomplete listing", file=sys.stderr)
            if data.get("listing_error") == "invalid":
                print('[{"IsDir":true}]')
                sys.exit(0)
            prefix = source if source.endswith(":") else source + "/"
            entries = {}
            for path, directory in files.items():
                if not path.startswith(prefix):
                    continue
                relative = path[len(prefix):]
                if "--recursive" not in args and "/" in relative:
                    relative = relative.split("/")[0]
                    directory = True
                if directory or "--dirs-only" not in args:
                    entries[relative] = {"Path": relative, "Name": relative.split("/")[-1], "IsDir": directory}
            print(json.dumps(list(entries.values())))
    else:
        if data.get("slow"):
            time.sleep(2.2)
        if command in ("copy", "move") and source.startswith("/"):
            root = Path(source)
            target = paths[1]
            directories = []
            for item in root.rglob("*"):
                key = target + "/" + str(item.relative_to(root))
                if item.is_dir():
                    directories.append(item)
                    if not data.get("drop_empty"):
                        files[key] = True
                else:
                    files[key] = False
                    if command == "move":
                        item.unlink()
            if command == "move":
                for item in reversed(directories):
                    item.rmdir()
        elif command in ("move", "moveto") and files[source]:
            target = paths[1]
            local = target.startswith("/")
            if data.get("dir_move"):
                if not data.get("drop_empty"):
                    files[target] = True
                del files[source]
            for path, directory in list(files.items()):
                if not path.startswith(source + "/"):
                    continue
                if directory and ("--create-empty-src-dirs" not in args or data.get("drop_empty")):
                    continue
                if local:
                    item = Path(target + path[len(source):])
                    if directory:
                        item.mkdir(parents=True, exist_ok=True)
                    else:
                        item.parent.mkdir(parents=True, exist_ok=True)
                        item.write_text("download")
                else:
                    files[target] = True
                    files[target + path[len(source):]] = directory
                if data.get("keep_file") and not directory:
                    continue
                if not directory or (local and "--delete-empty-src-dirs" in args):
                    del files[path]
        elif command == "mkdir":
            if not data.get("drop_empty"):
                files[source] = True
        elif command in ("rmdir", "rmdirs"):
            for path in list(files):
                if path.startswith(source + "/"):
                    assert command == "rmdirs" and files[path]
                    del files[path]
            if not data.get("keep_root"):
                del files[source]
        elif command in ("copyto", "moveto"):
            target = paths[1]
            if target.startswith("/"):
                Path(target).write_text("download")
            else:
                assert target not in files
                files[target] = files[source]
            if command == "moveto":
                del files[source]
        else:
            assert command in ("deletefile", "purge")
            del files[source]
        state.write_text(json.dumps(data))
'''


def settings(**values):
    return {"op": "settings", "settings": values}


def exchange(folder, requests, *, expected_files=None, **data):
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
        if expected_files is not None:
            actual = json.loads((root / "state").read_text())["files"]
            if actual != expected_files:
                raise AssertionError(f"Expected {expected_files}, got {actual}")
        for request in requests:
            if request.get("destinationLocal"):
                target = root / Path(request["paths"][0]).name
                if target.is_dir():
                    if not (target / "empty").is_dir():
                        raise AssertionError("Missing empty directory")
                    target /= "file"
                if target.read_text() != "download":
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

    def test_bucket_synthetic_stat_checks_exact_keys_and_prefixes(self):
        for backend in ("s3", "b2"):
            with self.subTest(backend=backend):
                files = {"work:archive/file": False, "work:archive/out/file2": False,
                         "work:archive/out/used/child": False}
                replies, _ = exchange("s3-b2", [
                    settings(bucket="archive"),
                    {"op": "copy", "paths": ["/file"], "dest": "/out", "overwrite": False},
                    {"op": "move", "paths": ["/file"], "dest": "/out", "overwrite": False},
                    {"op": "rename", "path": "/out/file", "to": "used", "overwrite": False},
                    {"op": "move", "paths": ["/out/file"], "dest": "/fresh", "overwrite": False},
                    {"op": "rename", "path": "/fresh/file", "to": "new", "overwrite": False},
                ], files=files, bucket_stat=True, remotes=f"work: {backend}",
                    expected_files={**files, "work:archive/fresh/new": False})
                conflict = {"op": "error", "message": "The destination already exists."}
                self.assertEqual([r for r in replies if r["op"] != "progress"],
                                 [DONE, DONE, conflict, conflict, DONE, DONE])

    def test_bucket_listing_failure_keeps_source(self):
        files = {"work:archive/file": False}
        for error in ("missing", "partial", "invalid"):
            with self.subTest(error=error):
                replies, calls = exchange("s3-b2", [
                    settings(remote="work"),
                    {"op": "rename", "path": "/archive/file", "to": "new"},
                ], files=files, bucket_stat=True, listing_error=error, expected_files=files)
                self.assertEqual(replies[-1]["op"], "error")
                self.assertEqual(calls[-1][-1], "work:archive")
                self.assertTrue(all(c[0] == "lsjson" for c in calls))

    def test_bucket_upload_refuses_empty_local_directories(self):
        files = {"work:archive/out/other": False}
        features = {"Features": {"CanHaveEmptyDirectories": False}}
        for operation in ("copy", "move"):
            for name in ("blank", "onlyempty", "mixed"):
                for backend in ("s3", "b2"):
                    with self.subTest(operation=operation, tree=name, backend=backend), fixture() as root:
                        (root / "blank").mkdir()
                        (root / "onlyempty/child/deep").mkdir(parents=True)
                        (root / "mixed/nested/empty").mkdir(parents=True)
                        (root / "mixed/nested/file").write_text("mixed")
                        source = root / name
                        before = sorted(source.rglob("*"))
                        replies, calls = exchange("s3-b2", [
                            settings(bucket="archive"),
                            {"op": operation, "paths": [str(source)], "dest": "/out", "sourceLocal": True},
                        ], files=files, bucket_stat=True, remotes=f"work: {backend}", features=features,
                            drop_empty=True, expected_files=files)
                        self.assertEqual(replies[-1]["op"], "error")
                        self.assertIn("empty directories", replies[-1]["message"])
                        self.assertTrue(source.is_dir())
                        self.assertEqual(sorted(source.rglob("*")), before)
                        if name == "mixed":
                            self.assertEqual((source / "nested/file").read_text(), "mixed")
                        self.assertEqual([call[0] for call in calls], ["listremotes", "backend"])

    def test_upload_fails_closed_when_empty_directory_support_is_unknown(self):
        for config in ({}, {"features": {"Features": {"CanHaveEmptyDirectories": "true"}}}, {"fail": "backend"}):
            with self.subTest(config=config), fixture() as root:
                (root / "first").mkdir()
                (root / "first/file").write_text("keep")
                (root / "empty").mkdir()
                replies, calls = exchange("nextcloud", [
                    settings(remote="work"),
                    {"op": "move", "paths": [str(root / "first"), str(root / "empty")],
                     "dest": "/out", "sourceLocal": True},
                ], files={}, expected_files={}, **config)
                self.assertEqual(replies[-1]["op"], "error")
                self.assertIn("empty directories", replies[-1]["message"])
                self.assertEqual((root / "first/file").read_text(), "keep")
                self.assertTrue((root / "empty").is_dir())
                self.assertEqual([call[0] for call in calls], ["backend"])

    def test_local_directory_uploads_succeed_when_representable(self):
        for operation in ("copy", "move"):
            for folder in ("s3-b2", "nextcloud"):
                with self.subTest(operation=operation, folder=folder), fixture() as root:
                    supports_empty = folder == "nextcloud"
                    source = root / "incoming"
                    (source / "nested").mkdir(parents=True)
                    (source / "nested/file").write_text("upload")
                    config = {"remote": "work"}
                    target = "work:out/incoming"
                    if supports_empty:
                        (source / "nested/empty").mkdir()
                    else:
                        config["bucket"] = "archive"
                        target = "work:archive/out/incoming"
                    expected = {target + "/nested/file": False}
                    if supports_empty:
                        expected.update({target: True, target + "/nested": True, target + "/nested/empty": True})
                    replies, calls = exchange(folder, [
                        settings(**config),
                        {"op": operation, "paths": [str(source)], "dest": "/out", "sourceLocal": True},
                    ], files={}, expected_files=expected, features={"Features": {"CanHaveEmptyDirectories": supports_empty}},
                        drop_empty=not supports_empty, bucket_stat=not supports_empty)
                    self.assertEqual(replies[-1], DONE)
                    self.assertEqual(any(call[0] == "backend" for call in calls), supports_empty)
                    if operation == "copy":
                        self.assertEqual((source / "nested/file").read_text(), "upload")
                    else:
                        self.assertFalse(source.exists())

    def test_local_move_rejects_overlapping_sources_before_mutation(self):
        files = {"work:archive/out/other": False}
        features = {"Features": {"CanHaveEmptyDirectories": False}}
        cases = (
            ("child-then-parent", lambda r: [str(r / "parent/nested"), str(r / "parent")]),
            ("parent-then-child", lambda r: [str(r / "parent"), str(r / "parent/nested")]),
            ("file-then-parent", lambda r: [str(r / "parent/nested/file"), str(r / "parent")]),
            ("parent-then-file", lambda r: [str(r / "parent"), str(r / "parent/nested/file")]),
            ("symlink-alias", lambda r: [str(r / "alias/nested"), str(r / "parent")]),
            ("duplicate-path", lambda r: [str(r / "parent"), str(r / "parent") + "/"]),
        )
        for label, build in cases:
            with self.subTest(case=label), fixture() as root:
                (root / "parent/nested").mkdir(parents=True)
                (root / "parent/nested/file").write_text("keep")
                (root / "alias").symlink_to(root / "parent")
                replies, calls = exchange("s3-b2", [
                    settings(bucket="archive"),
                    {"op": "move", "paths": build(root), "dest": "/out", "sourceLocal": True},
                ], files=files, bucket_stat=True, remotes="work: s3", features=features,
                    drop_empty=True, expected_files=files)
                self.assertEqual(replies[-1]["op"], "error")
                self.assertIn("overlapping", replies[-1]["message"])
                self.assertEqual((root / "parent/nested/file").read_text(), "keep")
                self.assertEqual(calls, [])

        with fixture() as root:
            (root / "dir").mkdir()
            (root / "dir/a").write_text("a")
            (root / "dir2").mkdir()
            (root / "dir2/b").write_text("b")
            expected = {
                "work:archive/out/other": False,
                "work:archive/out/dir/a": False,
                "work:archive/out/dir2/b": False,
            }
            replies, _ = exchange("s3-b2", [
                settings(bucket="archive"),
                {"op": "move", "paths": [str(root / "dir"), str(root / "dir2")], "dest": "/out", "sourceLocal": True},
            ], files=files, bucket_stat=True, remotes="work: s3", features=features,
                drop_empty=True, expected_files=expected)
            self.assertEqual(replies[-1], DONE)
            self.assertFalse((root / "dir").exists())
            self.assertFalse((root / "dir2").exists())

    def test_local_move_rejects_nested_bind_mount_overlap_in_both_orders(self):
        plugin = PLUGINS / "s3-b2/bin/run"
        orders = (
            ("child-bind-first", lambda r: [str(r / "mounted/file"), str(r / "parent")]),
            ("parent-first", lambda r: [str(r / "parent"), str(r / "mounted/file")]),
            ("dir-bind-first", lambda r: [str(r / "mounted"), str(r / "parent")]),
            ("parent-then-dir-bind", lambda r: [str(r / "parent"), str(r / "mounted")]),
        )
        for label, build in orders:
            with self.subTest(case=label), fixture() as root:
                (root / "parent/nested").mkdir(parents=True)
                (root / "parent/nested/file").write_text("keep")
                (root / "mounted").mkdir()
                bwrap = shutil.which("bwrap")
                probe = subprocess.run(
                    [bwrap, "--ro-bind", "/", "/", "--bind", str(root), str(root),
                     "--bind", str(root / "parent/nested"), str(root / "mounted"),
                     "--", sys.executable, "-c", "print('ok')"],
                    capture_output=True, text=True,
                ) if bwrap else None
                if probe and probe.returncode == 0:
                    log = root / "calls.jsonl"
                    fake = root / "bin"
                    fake.mkdir()
                    rclone = fake / "rclone"
                    rclone.write_text("#!/usr/bin/env python3\nimport json, sys\nopen(%r, 'a').write(json.dumps(sys.argv[1:]) + '\\n')\n" % str(log))
                    rclone.chmod(0o755)
                    env = dict(os.environ, PATH=f"{fake}:{os.environ.get('PATH', '')}", PYTHONDONTWRITEBYTECODE="1")
                    payload = "\n".join(json.dumps(msg) for msg in (
                        settings(bucket="archive"),
                        {"op": "move", "paths": build(root), "dest": "/out", "sourceLocal": True},
                    )) + "\n"
                    run = subprocess.run(
                        [bwrap, "--ro-bind", "/", "/", "--bind", str(root), str(root),
                         "--bind", str(root / "parent/nested"), str(root / "mounted"),
                         "--", sys.executable, "-B", str(plugin)],
                        input=payload, capture_output=True, text=True, env=env, check=True,
                    )
                    replies = [json.loads(line) for line in run.stdout.splitlines() if line.strip()]
                    self.assertEqual(replies[-1]["op"], "error")
                    self.assertIn("overlapping", replies[-1]["message"])
                    self.assertEqual((root / "parent/nested/file").read_text(), "keep")
                    self.assertFalse(log.exists())
                else:
                    import importlib.machinery
                    import importlib.util
                    import time
                    parent_info = os.stat(root / "parent")
                    nested_info = os.stat(root / "parent/nested")
                    file_info = os.lstat(root / "parent/nested/file")
                    spec = importlib.util.spec_from_loader("s3_b2_run", importlib.machinery.SourceFileLoader("s3_b2_run", str(plugin)))
                    mod = importlib.util.module_from_spec(spec)
                    spec.loader.exec_module(mod)
                    drive = mod.Drive()
                    drive.deadline = time.monotonic() + 30.0
                    drive.next_heartbeat = None
                    if "dir-bind" in label:
                        overlap = ({(parent_info.st_dev, parent_info.st_ino): 1, (nested_info.st_dev, nested_info.st_ino): 0}, {})
                    else:
                        overlap = ({(parent_info.st_dev, parent_info.st_ino): 1}, {(nested_info.st_dev, nested_info.st_ino): {0}})
                    with self.assertRaises(mod.OperationError) as ctx:
                        drive.inspect_local_directory(str(root / "parent"), overlap=overlap, self_index=1)
                    self.assertIn("overlapping", str(ctx.exception))
                    self.assertTrue(file_info.st_size > 0)

    def test_folder_moves_do_not_require_drive_shortcut_metadata(self):
        for folder in PROVIDERS.keys() - {"google-drive"}:
            with self.subTest(folder=folder):
                replies, calls = exchange(folder, [
                    settings(remote="work"),
                    {"op": "move", "paths": ["/dir"], "dest": "/out", "overwrite": True},
                ], files={"work:dir": True, "work:dir/file": False, "work:out/dir": True,
                          "work:out/dir/keep": False, "work:dir/empty": True, "work:dir/empty/deep": True},
                    expected_files={"work:out/dir": True, "work:out/dir/file": False, "work:out/dir/keep": False,
                                    "work:out/dir/empty": True, "work:out/dir/empty/deep": True})
                self.assertEqual(replies[-1], DONE)
                self.assertIn(["rmdirs", "--", "work:dir"], calls)

    def test_empty_folder_rename_verifies_destination_before_cleanup(self):
        for dropped in (False, True):
            with self.subTest(dropped=dropped):
                replies, calls = exchange("nextcloud", [
                    settings(remote="work"), {"op": "rename", "path": "/blank", "to": "renamed"},
                ], files={"work:blank": True}, drop_empty=dropped,
                    expected_files={"work:blank" if dropped else "work:renamed": True})
                self.assertEqual(replies[-1]["op"], "error" if dropped else "done")
                self.assertEqual(any(c[0] in ("rmdir", "rmdirs") for c in calls), not dropped)

    def test_server_side_move_requires_destination_without_recursive_cleanup(self):
        for dropped in (False, True):
            with self.subTest(dropped=dropped):
                replies, calls = exchange("nextcloud", [
                    settings(remote="work"), {"op": "rename", "path": "/blank", "to": "renamed"},
                ], files={"work:blank": True}, dir_move=True, drop_empty=dropped,
                    expected_files={} if dropped else {"work:renamed": True})
                self.assertEqual(replies[-1]["op"], "error" if dropped else "done")
                self.assertFalse(any("--recursive" in c or c[0] in ("mkdir", "rmdir", "rmdirs") for c in calls))

    def test_folder_move_rechecks_source_and_refuses_leftover_files(self):
        for keep_file in (False, True):
            with self.subTest(keep_file=keep_file):
                expected = {"work:dir": True, "work:out/dir": True, "work:out/dir/file": False}
                if keep_file:
                    expected["work:dir/file"] = False
                replies, calls = exchange("nextcloud", [
                    settings(remote="work"), {"op": "move", "paths": ["/dir"], "dest": "/out"},
                ], files={"work:dir": True, "work:dir/file": False},
                    keep_file=keep_file, keep_root=True, expected_files=expected)
                self.assertEqual(replies[-1]["op"], "error")
                self.assertEqual(any(c[0] == "rmdirs" for c in calls), not keep_file)

    def test_missing_nested_destination_keeps_source_directories(self):
        files = {"work:dir": True, "work:dir/empty": True, "work:dir/file": False}
        replies, calls = exchange("nextcloud", [
            settings(remote="work"), {"op": "move", "paths": ["/dir"], "dest": "/out"},
        ], files=files, drop_empty=True,
            expected_files={"work:dir": True, "work:dir/empty": True,
                            "work:out/dir": True, "work:out/dir/file": False})
        self.assertEqual(replies[-1]["op"], "error")
        self.assertFalse(any(c[0] in ("rmdir", "rmdirs") for c in calls))

    def test_directory_download_removes_empty_remote_root(self):
        replies, calls = exchange("nextcloud", [
            settings(remote="work"), {"op": "move", "paths": ["/dir"], "destinationLocal": True},
        ], files={"work:dir": True, "work:dir/empty": True, "work:dir/file": False}, expected_files={})
        self.assertEqual(replies[-1], DONE)
        self.assertIn(["rmdir", "--", "work:dir"], calls)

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
