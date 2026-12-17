"""Exercise the Google Drive place through its executable and an isolated PATH."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


RUN = Path(__file__).resolve().parents[1] / "examples/plugins/google-drive/bin/run"
READY = {"op": "ready", "protocolVersion": 1}
DONE = {"op": "done"}
HELLO = {"op": "hello", "protocolVersion": 1}
ROOT_LIST = {"op": "list", "path": "/"}
STUB = r'''import json
from pathlib import Path
import sys

args = sys.argv[1:]
with Path("calls.jsonl").open("a") as log:
    print(json.dumps(args), file=log)
# Sample input: {"config": {"work": {"type": "drive"}}, "stat": {"work:Docs": true}}
fixture = json.loads(Path("fixture.json").read_text())
if args == ["config", "dump"]:
    print(json.dumps(fixture.get("config", {})))
else:
    separator = args.index("--")
    paths = args[separator + 1:]
    if args[0] == "lsjson" and "--stat" in args:
        directory = fixture.get("stat", {}).get(paths[0])
        if directory is None:
            status = fixture.get("missing_status", 3)
            if status == 0:
                print("null")
            sys.exit(status)
        print(json.dumps({"IsDir": directory}))
    elif args[0] == "lsjson":
        print(json.dumps(fixture.get("listing", [])))
    elif fixture.get("fail") == args[0]:
        print("sensitive-token", file=sys.stderr)
        sys.exit(7)
'''


class DrivePlugin(unittest.TestCase):
    def setUp(self):
        self.root = Path(tempfile.mkdtemp(prefix="flea-google-drive-", dir="/tmp"))
        self.marker = self.root / ".flea-test-sandbox"
        self.marker.touch()
        self.addCleanup(self.clean_fixture)
        self.bin_dir = self.root / "bin"
        self.bin_dir.mkdir()
        (self.bin_dir / "python3").symlink_to(sys.executable)
        self.stub = self.bin_dir / "rclone"
        self.stub.write_text("#!/usr/bin/env python3\n" + STUB)
        self.stub.chmod(0o755)
        self.fixture = {"config": {"work": {"type": "drive"}}}

    def clean_fixture(self):
        if (self.root.parent != Path("/tmp") or not self.root.name.startswith("flea-google-drive-")
                or not self.marker.is_file()):
            raise RuntimeError("Refused unmarked test fixture cleanup")
        shutil.rmtree(self.root)

    def exchange(self, *requests):
        (self.root / "fixture.json").write_text(json.dumps(self.fixture))
        log = self.root / "calls.jsonl"
        log.unlink(missing_ok=True)
        result = subprocess.run(
            [RUN], input="".join(json.dumps(doc) + "\n" for doc in requests),
            text=True, capture_output=True, check=True, timeout=10, cwd=self.root,
            env={**os.environ, "PATH": str(self.bin_dir), "LC_ALL": "C"},
        )
        self.assertEqual(result.stderr, "")
        # Sample input: {"op":"ready","protocolVersion":1}
        replies = [json.loads(line) for line in result.stdout.splitlines()]
        # Sample input: ["lsjson", "--no-mimetype", "--", "work:"]
        self.calls = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
        return replies

    def test_handshake_settings_cache_and_cancel(self):
        self.fixture["config"] = {
            "other": {"type": "s3"},
            "-bad": {"type": "drive"},
            "work": {"type": "drive"},
            "later": {"type": "drive"},
        }
        replies = self.exchange(
            HELLO, ROOT_LIST, ROOT_LIST,
            {"op": "settings", "settings": {"remote": "personal:", "sharedWithMe": True}},
            {"op": "list", "path": "/a b"},
            {"op": "settings", "settings": {}}, ROOT_LIST, {"op": "cancel"},
        )
        empty_list = {"op": "list", "entries": []}
        self.assertEqual(replies, [READY, empty_list, empty_list, DONE, empty_list, DONE, empty_list])
        root_call = ["lsjson", "--no-mimetype", "--", "work:"]
        self.assertEqual(self.calls, [
            ["config", "dump"], root_call, root_call,
            ["lsjson", "--no-mimetype", "--drive-shared-with-me", "--", "personal:a b"],
            ["config", "dump"], root_call,
        ])

    def test_hello_initial_settings(self):
        replies = self.exchange({**HELLO, "settings": {"remote": "personal"}}, ROOT_LIST)
        self.assertEqual(replies, [READY, {"op": "list", "entries": []}])
        self.assertEqual(self.calls, [["lsjson", "--no-mimetype", "--", "personal:"]])


    def assert_error(self, reply, phrase):
        self.assertEqual(reply.get("op"), "error")
        self.assertIn(phrase, reply["message"])
        self.assertNotIn("\n", reply["message"])

    def test_missing_rclone(self):
        self.stub.unlink()
        ready, error = self.exchange(HELLO, ROOT_LIST)
        self.assertEqual(ready, READY)
        self.assertEqual(error, {"op": "error", "message":
            "rclone is not installed. Install rclone and configure a Google Drive remote."})
        self.assertEqual(self.calls, [])

    def test_missing_drive_remote(self):
        self.fixture["config"] = {"other": {"type": "s3"}, "-bad": {"type": "drive"}}
        _, error = self.exchange(HELLO, ROOT_LIST)
        self.assertEqual(error, {"op": "error", "message":
            "No Google Drive remote found in rclone config. Run rclone config to add one."})

    def test_remote_rejects_options_and_invalid_names(self):
        for remote in ("-flag", ":", "work::", "work/path", "work name", " work ",
                       "work\x00", "work\n", "a" * 129):
            with self.subTest(remote=remote):
                _, error = self.exchange({**HELLO, "settings": {"remote": remote}}, ROOT_LIST)
                self.assert_error(error, "Invalid rclone remote name")
                self.assertEqual(self.calls, [])

    def test_list_filters_names_and_normalizes_metadata(self):
        unsafe = ["", ".", "..", "a/b", "a\\b", "a\0", "a\n", "a\x80",
                  "a" * 256, "\u00e9" * 128, "\ud800", "duplicate", "duplicate"]
        unsafe.extend("a" + chr(code) for code in (
            0x061C, 0x200E, 0x200F, *range(0x202A, 0x202F), *range(0x2066, 0x206A),
        ))
        self.fixture["listing"] = [
            {"Name": "Docs", "IsDir": True, "Size": 99, "ModTime": "2026-12-17T00:30:05.456+02:00"},
            {"Name": "a.txt", "IsDir": False, "Size": 5, "ModTime": "2026-12-17T13:00:01.123456789Z"},
            {"Name": "-flag", "IsDir": False, "Size": -1, "ModTime": "invalid"},
            {"Name": "b.txt", "IsDir": False, "Size": True, "ModTime": "2026-12-17T13:00:01+00:99"},
        ] + [{"Name": name, "IsDir": False} for name in unsafe]
        _, reply = self.exchange(HELLO, {"op": "list", "path": "/a//nested/"})
        self.assertEqual(self.calls[-1], ["lsjson", "--no-mimetype", "--", "work:a/nested"])
        self.assertEqual(reply, {"op": "list", "entries": [
            {"name": "Docs", "kind": "dir", "size": 0, "mtime": "2026-12-16T22:30:05Z"},
            {"name": "a.txt", "kind": "file", "size": 5, "mtime": "2026-12-17T13:00:01Z"},
            {"name": "-flag", "kind": "file", "size": 0, "mtime": 0},
            {"name": "b.txt", "kind": "file", "size": 0, "mtime": 0},
        ]})

    def test_large_list_reports_operation_error(self):
        self.fixture["listing"] = [{"Name": str(n), "IsDir": False} for n in range(257)]
        _, error = self.exchange(HELLO, ROOT_LIST)
        self.assert_error(error, "256-item listing limit")
        self.fixture["listing"] = [
            {"Name": str(n) + "a" * 250, "IsDir": False, "ModTime": "2026-12-17T13:00:01Z"}
            for n in range(256)
        ]
        _, error = self.exchange(HELLO, ROOT_LIST)
        self.assert_error(error, "listing size limit")

    def test_rename_checks_overwrite_and_passes_shared_flag(self):
        rename = {"op": "rename", "path": "/Docs/a", "to": "-flag", "overwrite": False}
        hello = {**HELLO, "settings": {"remote": "work", "sharedWithMe": True}}
        for missing_status in (0, 3, 4):
            with self.subTest(missing_status=missing_status):
                self.fixture["missing_status"] = missing_status
                self.assertEqual(self.exchange(hello, rename), [READY, DONE])
                self.assertEqual(self.calls, [
                    ["lsjson", "--stat", "--drive-shared-with-me", "--", "work:Docs/-flag"],
                    ["moveto", "--drive-shared-with-me", "--", "work:Docs/a", "work:Docs/-flag"],
                ])
        self.fixture["stat"] = {"work:Docs/-flag": False}
        _, error = self.exchange(hello, rename)
        self.assert_error(error, "destination already exists")
        self.assertEqual(len(self.calls), 1)
        self.assertEqual(self.exchange(hello, {**rename, "overwrite": True}), [READY, DONE])
        self.assertEqual([call[0] for call in self.calls], ["moveto"])

    def test_rename_rejects_root_and_bad_names(self):
        rename = {"op": "rename", "path": "/item", "to": "valid"}
        requests = [{**rename, "path": "//"}]
        requests.extend({**rename, "to": name} for name in (
            "", ".", "..", "x/y", "x\\y", "x\0y", "x\ny", "x\u202ey", "a" * 256,
        ))
        _, root_error, *name_errors = self.exchange(HELLO, *requests)
        self.assert_error(root_error, "Cannot rename the Google Drive root")
        for reply in name_errors:
            self.assert_error(reply, "Invalid rename target")
        self.assertEqual(self.calls, [])

    def test_copy_and_move_files_and_directories_in_all_directions(self):
        source = self.root / "source"
        source.mkdir()
        (source / "-file").touch()
        (source / "empty dir").mkdir()
        destination = self.root / "destination"
        destination.mkdir()
        self.fixture["stat"] = {"work:docs/-file": False, "work:docs/empty dir": True}
        for operation in ("copy", "move"):
            for source_local, dest_local in ((True, False), (False, True), (False, False)):
                with self.subTest(operation=operation, source_local=source_local, dest_local=dest_local):
                    src = str(source) if source_local else "/docs"
                    dest = str(destination) if dest_local else "/destination"
                    request = {"op": operation, "paths": [src + "/-file", src + "/empty dir"],
                               "dest": dest, "sourceLocal": source_local, "destinationLocal": dest_local,
                               "overwrite": False}
                    self.assertEqual(self.exchange(HELLO, request), [
                        READY,
                        {"op": "progress", "done": 1, "total": 2, "message": "-file"},
                        {"op": "progress", "done": 2, "total": 2, "message": "empty dir"},
                        DONE,
                    ])
                    src = src if source_local else "work:docs"
                    dest = dest if dest_local else "work:destination"
                    flags = ["--create-empty-src-dirs"]
                    if operation == "move":
                        flags.append("--delete-empty-src-dirs")
                    commands = {operation, operation + "to", "mkdir", "rmdir"}
                    mutations = [call for call in self.calls if call[0] in commands]
                    mkdir = ["mkdir", "--", dest + "/empty dir"]
                    directory_transfer = [operation, *flags, "--", src + "/empty dir", dest + "/empty dir"]
                    if operation == "move" and not (source_local or dest_local):
                        directory_steps = [directory_transfer, mkdir]
                    else:
                        directory_steps = [mkdir, directory_transfer]
                    if operation == "move" and not source_local:
                        directory_steps.append(["rmdir", "--", src + "/empty dir"])
                    self.assertEqual(mutations, [
                        [operation + "to", "--", src + "/-file", dest + "/-file"], *directory_steps,
                    ])

    def test_transfer_refuses_existing_local_or_drive_destinations(self):
        self.fixture["stat"] = {"work:docs/a": False, "work:dest/a": False}
        (self.root / "a").symlink_to(self.root / "missing")
        for operation in ("copy", "move"):
            for destination, local in (("/dest", False), (str(self.root), True)):
                with self.subTest(operation=operation, local=local):
                    request = {"op": operation, "paths": ["/docs/a"], "dest": destination,
                               "destinationLocal": local, "overwrite": False}
                    _, error = self.exchange(HELLO, request)
                    self.assert_error(error, "destination already exists")
                    stats = [call[-1] for call in self.calls if call[0] == "lsjson"]
                    self.assertEqual(stats, ["work:docs/a"] if local else ["work:docs/a", "work:dest/a"])
                    self.assertFalse(any(call[0].startswith(operation) for call in self.calls))

    def test_transfer_refuses_self_and_descendant_even_with_overwrite(self):
        self.fixture["stat"] = {"work:Docs": True}
        for operation in ("copy", "move"):
            for dest in ("/", "/Docs", "///Docs//child///"):
                with self.subTest(operation=operation, dest=dest):
                    _, error = self.exchange(HELLO, {"op": operation, "paths": ["/Docs"],
                                                    "dest": dest, "overwrite": True})
                    self.assert_error(error, "itself or its own descendant")
                    self.assertEqual(self.calls, [["config", "dump"], ["lsjson", "--stat", "--", "work:Docs"]])

    def test_delete_chooses_file_or_directory_and_refuses_root(self):
        self.fixture["stat"] = {"work:a": False, "work:Docs": True}
        self.assertEqual(self.exchange(HELLO, {"op": "delete", "paths": ["/a", "/Docs"]}), [READY, DONE])
        self.assertEqual(self.calls, [
            ["config", "dump"],
            ["lsjson", "--stat", "--", "work:a"], ["deletefile", "--", "work:a"],
            ["lsjson", "--stat", "--", "work:Docs"], ["purge", "--", "work:Docs"],
        ])
        _, error = self.exchange(HELLO, {"op": "delete", "paths": ["/a", "///"]})
        self.assert_error(error, "Cannot delete the Google Drive root")
        self.assertEqual(self.calls, [])

    def test_invalid_paths_and_flags_never_reach_rclone(self):
        copy = {"op": "copy", "paths": ["/Docs"], "dest": "/destination"}
        requests = [{"op": "list", "path": path} for path in (
            "relative", "/a/../b", "/./b", "/a\\b", "/a\0b", "/a\nb", "/a\x81b",
        )]
        requests.extend([
            {**copy, "sourceLocal": True, "destinationLocal": True},
            {**copy, "paths": []},
            {**copy, "paths": ["work:relative"], "sourceLocal": True},
            {**copy, "dest": "/a\0", "destinationLocal": True},
            {**copy, "dest": "/a/../b"},
            {**copy, "overwrite": "false"},
            {"op": "delete", "paths": ["/a/.."]},
        ])
        ready, *errors = self.exchange(HELLO, *requests)
        self.assertEqual(ready, READY)
        self.assertTrue(all(reply["op"] == "error" for reply in errors))
        self.assertEqual(self.calls, [])

    def test_stat_errors_fail_closed_and_rclone_errors_hide_stderr(self):
        rename = {"op": "rename", "path": "/a", "to": "new"}
        self.fixture["missing_status"] = 7
        _, error = self.exchange(HELLO, rename)
        self.assert_error(error, "rclone lsjson failed")
        self.assertEqual(self.calls[-1], ["lsjson", "--stat", "--", "work:new"])
        self.fixture["fail"] = "moveto"
        _, error = self.exchange(HELLO, {**rename, "overwrite": True})
        self.assert_error(error, "rclone moveto failed")
        self.assertNotIn("sensitive-token", error["message"])


if __name__ == "__main__":
    unittest.main()
