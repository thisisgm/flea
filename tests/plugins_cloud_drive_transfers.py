"""Cloud drive mutation, validation, and transfer tests."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
import shutil
import subprocess
import sys
import unittest

if __package__:
    from .plugins_cloud_drive_fixture import DONE, HELLO, PLUGINS, PROVIDERS, READY, ROOT, STUB, exchange, fixture, settings
else:
    from plugins_cloud_drive_fixture import DONE, HELLO, PLUGINS, PROVIDERS, READY, ROOT, STUB, exchange, fixture, settings


class CloudDriveTransfers(unittest.TestCase):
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
