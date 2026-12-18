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
LIST_REMOTES = ["listremotes", "--long"]
SHORTCUT_FLAGS = ["--drive-skip-shortcuts=false", "--drive-skip-dangling-shortcuts=false"]
SKIP_SHORTCUT_FLAGS = ["--drive-skip-shortcuts=true", "--drive-skip-dangling-shortcuts=true"]
DATE_FLAGS = ["--drive-use-created-date=false", "--drive-use-shared-date=false"]
STAT = ["lsjson", "--stat", *SHORTCUT_FLAGS, *DATE_FLAGS]
SHORTCUT_MIME = "application/vnd.google-apps.shortcut"
UNVERIFIED_FOLDER = "Could not verify the Google Drive folder before moving it."
SOURCE_NOT_EMPTY = "Could not remove the Google Drive source folder: it may still contain entries or shortcuts."
STUB = r'''import json
import os
from pathlib import Path
import sys
import time

args = sys.argv[1:]
with Path("calls.jsonl").open("a") as log:
    print(json.dumps(args), file=log)
# Sample input: {"remotes": "work:  drive\n", "stat": {"work:Docs": true}}
fixture_path = Path("fixture.json")
fixture = json.loads(fixture_path.read_text())
stats = fixture.setdefault("stat", {})


def update_move_scans(source):
    if "post_move_scan" in fixture:
        fixture.setdefault("scan_recursive", {})[source] = fixture["post_move_scan"]
    fixture.setdefault("scan_parent", {}).update(fixture.get("post_move_parent", {}))
    if fixture.get("post_move_warning"):
        fixture["scan_warning"] = source


env_keys = fixture.get("env_keys", [])
if env_keys:
    Path(f"{args[0]}-env.json").write_text(json.dumps({key: os.environ.get(key) for key in env_keys}))
if args == ["listremotes", "--long"]:
    print(fixture.get("remotes", ""), end="")
elif args[:2] == ["backend", "features"]:
    print(json.dumps({"Features": {"CanHaveEmptyDirectories": True}}))
else:
    separator = args.index("--")
    paths = args[separator + 1:]
    if args[0] == "lsjson" and "--stat" in args:
        directory = stats.get(paths[0])
        if directory is None or (directory and os.environ.get("RCLONE_FILES_ONLY")) or (
            not directory and os.environ.get("RCLONE_DIRS_ONLY")
        ):
            status = 0 if directory is not None else fixture.get("missing_status", 3)
            if status == 0:
                print("null")
            sys.exit(status)
        meta = fixture.get("stat_meta", {}).get(paths[0], {}).copy()
        if "--hash" not in args:
            meta.pop("Hashes", None)
        payload = {"IsDir": directory, "ID": f"id-{paths[0]}", "ModTime": "2026-12-17T00:00:00Z", "Size": 10}
        payload.update(meta)
        date_option = fixture.get("date_option")
        if date_option:
            flag = f"--drive-use-{date_option}-date=false"
            env_key = f"RCLONE_CONFIG_WORK_USE_{date_option.upper()}_DATE"
            flag_overrides_config = flag in args and not fixture.get("legacy_drive_flags")
            if not flag_overrides_config and os.environ.get(env_key) != "false":
                payload["ModTime"] = "2026-12-16T00:00:00Z"
        print(json.dumps(payload))
    elif args[0] == "lsjson":
        flood = fixture.get("flood")
        if flood and (not fixture.get("flood_recursive") or "--recursive" in args):
            stream = getattr(sys, flood).buffer
            chunk = b"x" * (16 * 1024)
            for _ in range(1025 if flood == "stdout" else 5):
                stream.write(chunk)
                stream.flush()
            time.sleep(30)
        rows = list(fixture.get("listing", []))
        if "--no-mimetype" not in args:
            if fixture.get("scan_warning") == paths[0]:
                print("Ignoring cyclic folder shortcut", file=sys.stderr)
            if "--recursive" in args:
                rows = fixture.get("scan_recursive", {}).get(paths[0], [])
            else:
                rows = fixture.get("scan_parent", {}).get(paths[0], [])
        if os.environ.get("RCLONE_RECURSIVE"):
            rows.extend(fixture.get("recursive_listing", []))
        print(json.dumps(rows))
    elif fixture.get("fail") == args[0]:
        print("sensitive-token", file=sys.stderr)
        sys.exit(7)
    elif args[0] in ("copyto", "moveto"):
        source, target = paths
        if fixture.get("slow_transfer"):
            time.sleep(4.2)
        if target.startswith("/"):
            race = fixture.get("local_race")
            if race:
                final = Path(race["target"])
                if "symlink" in race:
                    final.symlink_to(race["symlink"])
                else:
                    final.write_text("concurrent")
            replace = fixture.get("replace_source")
            if replace and replace.get("path") == source:
                fixture.setdefault("stat_meta", {})[source] = replace["meta"]
                fixture_path.write_text(json.dumps(fixture))
            Path(target).write_text("downloaded")
        else:
            races = fixture.setdefault("remote_files", {})
            if target == fixture.get("remote_race"):
                stats[target] = False
                races[target] = "concurrent"
            if target in stats and "--ignore-existing" in args:
                fixture_path.write_text(json.dumps(fixture))
                sys.exit(9 if "--error-on-no-transfer" in args else 0)
            stats[target] = stats.get(source, False)
            races[target] = "transferred"
            if args[0] == "moveto":
                update_move_scans(source)
                if not fixture.get("keep_move_source"):
                    stats.pop(source, None)
                    races.pop(source, None)
            fixture_path.write_text(json.dumps(fixture))
            if args[0] == "moveto" and not source.startswith("/") and "--error-on-no-transfer" in args:
                sys.exit(9)
    elif args[0] in ("copy", "move") and fixture.get("swap_directory"):
        final = Path(fixture["swap_directory"])
        final.rename(final.with_name("reserved"))
        final.symlink_to("unrelated", target_is_directory=True)
        (Path(paths[-1]) / "download").write_text("downloaded")
    elif args[0] == "mkdir" and "post_move_scan" in fixture and paths[0].startswith("/"):
        Path(paths[0]).mkdir(exist_ok=True)
    elif args[0] == "move" and "post_move_scan" in fixture:
        source, target = paths
        update_move_scans(source)
        fixture_path.write_text(json.dumps(fixture))
        (Path(target) / "download").write_text("downloaded")
    elif args[0] == "rmdirs":
        stats.pop(paths[0], None)
        fixture_path.write_text(json.dumps(fixture))
    elif args[0] == "deletefile":
        stats.pop(paths[0], None)
        fixture_path.write_text(json.dumps(fixture))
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
        self.fixture = {"remotes": "work:  drive\n"}

    def clean_fixture(self):
        if (self.root.parent != Path("/tmp") or not self.root.name.startswith("flea-google-drive-")
                or not self.marker.is_file()):
            raise RuntimeError("Refused unmarked test fixture cleanup")
        shutil.rmtree(self.root)

    def exchange(self, *requests, env=None):
        (self.root / "fixture.json").write_text(json.dumps(self.fixture))
        log = self.root / "calls.jsonl"
        log.unlink(missing_ok=True)
        result = subprocess.run(
            [RUN], input="".join(json.dumps(doc) + "\n" for doc in requests),
            text=True, capture_output=True, check=True, timeout=10, cwd=self.root,
            env={**os.environ, "PATH": str(self.bin_dir), "LC_ALL": "C", **(env or {})},
        )
        self.assertEqual(result.stderr, "")
        # Sample input: {"op":"ready","protocolVersion":1}
        replies = [json.loads(line) for line in result.stdout.splitlines()]
        # Sample input: ["lsjson", "--no-mimetype", "--", "work:"]
        self.calls = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
        return replies

    def test_handshake_settings_cache_and_cancel(self):
        self.fixture["remotes"] = (
            "\nbackup:  s3  drive backups\r\n-bad:  drive\nwrong format\n"
            "work:  drive\nWork:  drive\n account: drive\nnear: drive-extra\n"
            "personal: \tdrive \tWork files\r\nno-type:\n: drive\n"
        )
        replies = self.exchange(
            HELLO, ROOT_LIST, ROOT_LIST,
            {"op": "settings", "settings": {"remote": "personal:", "sharedWithMe": True}},
            {"op": "list", "path": "/a b"},
            {"op": "settings", "settings": {}}, ROOT_LIST, {"op": "cancel"},
        )
        empty_list = {"op": "list", "entries": []}
        self.assertEqual(replies, [READY, empty_list, empty_list, DONE, empty_list, DONE, empty_list])
        root_call = ["lsjson", "--no-mimetype", "--", "personal:"]
        self.assertEqual(self.calls, [
            LIST_REMOTES, root_call, root_call,
            ["lsjson", "--no-mimetype", "--drive-shared-with-me", "--", "personal:a b"],
            LIST_REMOTES, root_call,
        ])

    def test_hello_initial_settings(self):
        replies = self.exchange({**HELLO, "settings": {"remote": "personal"}}, ROOT_LIST)
        self.assertEqual(replies, [READY, {"op": "list", "entries": []}])
        self.assertEqual(self.calls, [["lsjson", "--no-mimetype", "--", "personal:"]])

    def test_operation_environment_is_removed_without_touching_remote_configuration(self):
        stripped = {
            "RCLONE_DRY_RUN": "true", "RCLONE_EXCLUDE": "*", "RCLONE_FILTER": "- anything",
            "RCLONE_FILES_ONLY": "true", "RCLONE_DIRS_ONLY": "true", "RCLONE_RECURSIVE": "true",
            "RCLONE_NO_MODTIME": "true", "RCLONE_STAT": "true", "RCLONE_JSON": "true",
            "RCLONE_TYPE": "s3", "RCLONE_DEST_AFTER": "/tmp/overwrite-target",
            "RCLONE_CPUPROFILE": "/tmp/cpu.prof", "RCLONE_FUTURE_UNKNOWN_FLAG": "1",
            "RCLONE_DRIVE_SHARED_WITH_ME": "true", "RCLONE_DRIVE_TRASHED_ONLY": "true",
            "RCLONE_DRIVE_STARRED_ONLY": "true", "RCLONE_CONFIG_WORK_SHARED_WITH_ME": "true",
            "RCLONE_CONFIG_WORK_TRASHED_ONLY": "true", "RCLONE_CONFIG_WORK_STARRED_ONLY": "true",
            "RCLONE_DRIVE_SKIP_SHORTCUTS": "true", "RCLONE_CONFIG_WORK_SKIP_SHORTCUTS": "true",
            "RCLONE_DRIVE_SKIP_DANGLING_SHORTCUTS": "true", "RCLONE_CONFIG_WORK_SKIP_DANGLING_SHORTCUTS": "true",
            "RCLONE_DRIVE_USE_CREATED_DATE": "true", "RCLONE_CONFIG_WORK_USE_CREATED_DATE": "true",
            "RCLONE_DRIVE_USE_SHARED_DATE": "true", "RCLONE_CONFIG_WORK_USE_SHARED_DATE": "true",
            "RCLONE_ERROR_ON_NO_TRANSFER": "true",
        }
        preserved = {
            "RCLONE_CONFIG": "/example/rclone.conf", "RCLONE_CONFIG_MYDRIVE_TOKEN": "fixture",
            "RCLONE_CONFIG_PASS": "fixture", "RCLONE_PASSWORD_COMMAND": "/example/password",
            "RCLONE_CONFIG_DIR": "/example/cfg", "RCLONE_CACHE_DIR": "/example/cache",
            "RCLONE_TEMP_DIR": "/example/tmp", "RCLONE_DRIVE_TOKEN": "fixture",
            "RCLONE_LOCAL_ENCODING": "Slash", "HTTPS_PROXY": "http://example.invalid",
        }
        env = {**stripped, **preserved}
        self.fixture["env_keys"] = list(env)
        self.assertEqual(self.exchange(HELLO, ROOT_LIST, env=env), [READY, {"op": "list", "entries": []}])
        # Sample input: {"RCLONE_DRY_RUN":null,"RCLONE_CONFIG":"/example/rclone.conf"}
        child_env = json.loads((self.root / "lsjson-env.json").read_text())
        self.assertEqual(child_env, {**dict.fromkeys(stripped), **preserved})

    def test_hyphenated_remote_directory_move_pins_drive_options(self):
        keys = ["SKIP_SHORTCUTS", "SKIP_DANGLING_SHORTCUTS", "USE_CREATED_DATE", "USE_SHARED_DATE"]
        skip_keys = [f"RCLONE_CONFIG_{remote}_{key}" for remote in ("MY_DRIVE", "MY-DRIVE") for key in keys[:2]]
        env_keys = [f"RCLONE_CONFIG_{remote}_{key}" for remote in ("MY_DRIVE", "MY-DRIVE") for key in keys]
        self.fixture.update(
            stat={"my-drive:Box": True},
            scan_parent={"my-drive:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            env_keys=env_keys,
        )
        hello = {**HELLO, "settings": {"remote": "my-drive"}}
        replies = self.exchange(hello, {
            "op": "move", "paths": ["/Box"], "dest": str(self.root), "destinationLocal": True,
        }, env=dict.fromkeys(env_keys, "true"))
        self.assertEqual(replies[-1], DONE)
        self.assertEqual(json.loads((self.root / "lsjson-env.json").read_text()), dict.fromkeys(env_keys, "false"))
        self.assertEqual(json.loads((self.root / "rmdirs-env.json").read_text()), dict.fromkeys(env_keys, "false"))
        move_env = json.loads((self.root / "move-env.json").read_text())
        self.assertEqual(move_env, {**dict.fromkeys(env_keys), **dict.fromkeys(skip_keys, "true")})

    def test_inherited_listing_filters_do_not_bypass_directory_conflict_or_recurse(self):
        local_dir = self.root / "incoming"
        local_dir.mkdir()
        (local_dir / "draft").write_text("local")
        self.fixture["stat"] = {"work:out/incoming": True}
        self.fixture["listing"] = [{"Name": "top.txt", "IsDir": False, "Size": 1, "ModTime": "2026-12-17T00:00:00Z"}]
        self.fixture["recursive_listing"] = [{"Name": "deep", "IsDir": False, "Size": 2, "ModTime": "2026-12-17T00:00:00Z"}]
        move_req = {"op": "move", "paths": [str(local_dir)], "sourceLocal": True, "dest": "/out", "overwrite": False}
        for env in (None, {"RCLONE_FILES_ONLY": "true", "RCLONE_DIRS_ONLY": "true", "RCLONE_RECURSIVE": "true"}):
            with self.subTest(env=env):
                (self.root / "calls.jsonl").unlink(missing_ok=True)
                _, listed, err = self.exchange(HELLO, ROOT_LIST, move_req, env=env)
                self.assertEqual([row["name"] for row in listed["entries"]], ["top.txt"])
                self.assert_error(err, "already exists")
                self.assertTrue((local_dir / "draft").is_file())
                self.assertFalse(any(call[0] in ("mkdir", "move") for call in self.calls))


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
        self.fixture["remotes"] = "other:  s3\n-bad:  drive\n"
        _, error = self.exchange(HELLO, ROOT_LIST)
        self.assertEqual(error, {"op": "error", "message":
            "No Google Drive remote found in rclone config. Run rclone config to add one."})
        self.assertEqual(self.calls, [LIST_REMOTES])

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

    def test_large_list_is_complete_or_reports_an_explicit_limit(self):
        rows = [{"Name": str(n) + "a" * 250, "IsDir": False} for n in range(10_000)]
        self.fixture["listing"] = rows
        _, listing = self.exchange(HELLO, ROOT_LIST)
        self.assertEqual([entry["name"] for entry in listing["entries"]], [row["Name"] for row in rows])
        rows.append({"Name": "extra", "IsDir": True})
        _, error = self.exchange(HELLO, ROOT_LIST)
        self.assert_error(error, "10,000-item listing limit")
        self.fixture["listing"] = [{"Name": str(n) + '"' * 250, "IsDir": False} for n in range(10_000)]
        _, error = self.exchange(HELLO, ROOT_LIST)
        self.assert_error(error, "listing size limit")

    def test_quiet_rclone_sends_periodic_progress_before_completion(self):
        self.fixture.update(stat={"work:file": False}, slow_transfer=True)
        for op in ("copy", "move"):
            with self.subTest(op=op):
                replies = self.exchange(HELLO, {"op": op, "paths": ["/file"], "dest": "/out"})
                self.assertEqual(replies[0], READY)
                self.assertGreaterEqual(len(replies[1:-2]), 2)
                for frame in replies[1:-2]:
                    self.assertEqual(frame, {"op": "progress", "done": 0, "total": 1})
                self.assertEqual(replies[-2], {"op": "progress", "done": 1, "total": 1, "message": "file"})
                self.assertEqual(replies[-1], DONE)

    def test_rclone_output_caps_abort_without_waiting_for_child_exit(self):
        for stream in ("stdout", "stderr"):
            with self.subTest(stream=stream):
                self.fixture["flood"] = stream
                _, error = self.exchange(HELLO, ROOT_LIST)
                self.assert_error(error, f"{stream} exceeded its output limit")

    def test_download_directory_move_refuses_a_preflight_scan_over_the_output_cap(self):
        self.fixture.update(
            stat={"work:Box": True, "work:ordinary.txt": False},
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            flood="stdout", flood_recursive=True,
        )
        replies = self.exchange(HELLO, {
            "op": "move", "paths": ["/ordinary.txt", "/Box"],
            "dest": str(self.root), "destinationLocal": True,
        })
        self.assertEqual(replies, [READY, {"op": "error", "message": UNVERIFIED_FOLDER}])
        self.assertIn("--recursive", self.calls[-1])
        self.assertEqual(self.calls[-1][-1], "work:Box")
        self.assertTrue(all(call[0] in ("listremotes", "lsjson") for call in self.calls))

    def test_rename_checks_overwrite_and_passes_shared_flag(self):
        rename = {"op": "rename", "path": "/Docs/a", "to": "-flag", "overwrite": False}
        hello = {**HELLO, "settings": {"remote": "work", "sharedWithMe": True}}
        self.fixture["stat"] = {"work:Docs/a": False}
        for missing_status in (0, 3, 4):
            with self.subTest(missing_status=missing_status):
                self.fixture["missing_status"] = missing_status
                self.assertEqual(self.exchange(hello, rename), [READY, DONE])
                self.assertEqual(self.calls, [
                    [*STAT, "--drive-shared-with-me", "--", "work:Docs/-flag"],
                    [*STAT, "--drive-shared-with-me", "--", "work:Docs/a"],
                    ["moveto", "--ignore-existing", "--drive-shared-with-me", "--",
                     "work:Docs/a", "work:Docs/-flag"],
                    [*STAT, "--drive-shared-with-me", "--", "work:Docs/a"],
                ])
        self.fixture["stat"] = {"work:Docs/-flag": False}
        _, error = self.exchange(hello, rename)
        self.assert_error(error, "destination already exists")
        self.assertEqual(len(self.calls), 1)
        self.fixture["stat"]["work:Docs/a"] = False
        self.assertEqual(self.exchange(hello, {**rename, "overwrite": True}), [READY, DONE])
        self.assertEqual([call[0] for call in self.calls], ["lsjson", "moveto", "lsjson"])

    def test_folder_rename_skips_shortcuts_and_reports_a_remaining_source(self):
        keys = ["RCLONE_CONFIG_WORK_SKIP_SHORTCUTS", "RCLONE_CONFIG_WORK_SKIP_DANGLING_SHORTCUTS"]
        self.fixture.update(
            stat={"work:Box": True}, scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            remote_race="work:New", env_keys=keys,
        )
        _, error = self.exchange(HELLO, {"op": "rename", "path": "/Box", "to": "New"})
        self.assert_error(error, "destination already exists")
        self.assertIn(["moveto", "--ignore-existing", *SKIP_SHORTCUT_FLAGS, "--", "work:Box", "work:New"],
                      self.calls)
        self.assertEqual(json.loads((self.root / "moveto-env.json").read_text()), dict.fromkeys(keys, "true"))
        self.assertFalse(any("--recursive" in call or call[0] == "rmdirs" for call in self.calls))

    def test_folder_rename_refuses_a_folder_shortcut(self):
        link = {"Name": "Link", "IsDir": True, "ID": "target-id\tlink-id"}
        self.fixture.update(stat={"work:Link": True}, stat_meta={"work:Link": link}, scan_parent={"work:": [link]})
        replies = self.exchange(HELLO, {"op": "rename", "path": "/Link", "to": "New", "overwrite": False})
        self.assertEqual(replies, [READY, {"op": "error", "message": "Cannot rename a Google Drive folder shortcut."}])
        self.assertEqual(self.calls, [
            LIST_REMOTES,
            [*STAT, "--", "work:New"],
            [*STAT, "--", "work:Link"],
        ])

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
        self.fixture["scan_parent"] = {
            "work:docs": [{"Name": "empty dir", "IsDir": True, "ID": "dir-id"}],
        }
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
                        flags.extend(["--delete-empty-src-dirs"] if source_local else SKIP_SHORTCUT_FLAGS)
                    commands = {operation, operation + "to", "copyto", "deletefile", "mkdir", "rmdir", "rmdirs"}
                    mutations = [call for call in self.calls if call[0] in commands]
                    mkdir = ["mkdir", "--", dest + "/empty dir"]
                    flags.append("--ignore-existing")
                    directory_transfer = [operation, *flags, "--", src + "/empty dir", dest + "/empty dir"]
                    if dest_local:
                        stage_call = mutations[0]
                        staged = Path(stage_call[-1])
                        self.assertEqual(stage_call[:3], ["copyto", "--", src + "/-file"])
                        self.assertEqual(staged.parent.parent, destination)
                        self.assertTrue(staged.parent.name.startswith(".flea-gdrive."))
                        self.assertFalse(staged.parent.exists())
                        self.assertEqual((destination / "-file").read_text(), "downloaded")
                        (destination / "-file").unlink()
                        self.assertTrue((destination / "empty dir").is_dir())
                        (destination / "empty dir").rmdir()
                        directory_call = next(call for call in mutations if call[0] == operation)
                        self.assertTrue(directory_call[-1].startswith("/proc/self/fd/"))
                        directory_steps = [directory_transfer[:-1] + [directory_call[-1]]]
                        file_steps = [stage_call]
                        if operation == "move":
                            file_steps.append(["deletefile", "--", src + "/-file"])
                            cleanup = mutations[-1]
                            self.assertEqual((cleanup[0], cleanup[-1]), ("rmdirs", src + "/empty dir"))
                            self.assertTrue(all(flag in cleanup for flag in SHORTCUT_FLAGS))
                            self.assertEqual(self.calls[-2][0], "lsjson")
                            self.assertIn("--recursive", self.calls[-2])
                            self.assertIn("--no-modtime", self.calls[-2])
                            directory_steps.append(cleanup)
                    else:
                        file_flags = ["--ignore-existing"]
                        if operation == "copy" or source_local:
                            file_flags.append("--error-on-no-transfer")
                        file_steps = [[operation + "to", *file_flags, "--", src + "/-file", dest + "/-file"]]
                        directory_steps = [mkdir, directory_transfer]
                    if operation == "move" and not (source_local or dest_local):
                        directory_steps = [
                            ["moveto", "--ignore-existing", *SKIP_SHORTCUT_FLAGS, "--",
                             src + "/empty dir", dest + "/empty dir"],
                        ]
                    self.assertEqual(mutations, file_steps + directory_steps)

    def test_directory_move_refuses_selected_and_nested_drive_shortcuts_before_any_transfer(self):
        folder = {"Name": "Box", "IsDir": True, "ID": "box-id"}
        regular = {"Name": "ordinary.txt", "IsDir": False, "ID": "ordinary-id"}
        for location, shortcut in (
            ("selected", {**folder, "ID": "other-dir\tbox-link"}),
            ("nested folder", {"Name": "link", "IsDir": True, "ID": "other-dir\tlink", "Path": "nested/link"}),
            ("nested file", {"Name": "link", "IsDir": False, "MimeType": SHORTCUT_MIME,
                             "ID": "link-id", "Path": "nested/link"}),
            ("dangling", {"Name": "link", "IsDir": False, "ID": "plainshortcutid",
                          "MimeType": SHORTCUT_MIME + ".dangling", "Path": "nested/link"}),
        ):
            with self.subTest(location=location):
                selected = location == "selected"
                self.fixture.update(
                    stat={"work:Box": True, "work:ordinary.txt": False},
                    stat_meta={"work:Box": {"ID": ""}},
                    scan_parent={"work:": [regular, shortcut if selected else folder]},
                    scan_recursive={"work:Box": [] if selected else [regular, shortcut]},
                )
                _, error = self.exchange(HELLO, {
                    "op": "move", "paths": ["/ordinary.txt", "/Box"],
                    "dest": str(self.root), "destinationLocal": True,
                })
                self.assert_error(error, "Drive shortcut")
                scans = [call for call in self.calls if call[0] == "lsjson" and "--stat" not in call]
                self.assertEqual([call[-1] for call in scans], ["work:"] if selected else ["work:", "work:Box"])
                self.assertEqual("--recursive" in scans[-1], not selected)
                self.assertEqual("--no-modtime" in scans[-1], not selected)
                for call in scans:
                    self.assertTrue(all(flag in call for flag in SHORTCUT_FLAGS))
                self.assertTrue(all(call[0] in ("listremotes", "lsjson") for call in self.calls))
                self.assertFalse((self.root / "ordinary.txt").exists())
                self.assertFalse((self.root / "Box").exists())

    def test_directory_move_refuses_missing_or_empty_entry_ids(self):
        self.fixture.update(
            stat={"work:Box": True},
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
        )
        for directory in (False, True):
            for identity in ({}, {"ID": ""}):
                with self.subTest(directory=directory, identity=identity):
                    entry = {"Name": "entry", "Path": "entry", "IsDir": directory, **identity}
                    self.fixture["scan_recursive"] = {"work:Box": [entry]}
                    _, error = self.exchange(HELLO, {
                        "op": "move", "paths": ["/Box"], "dest": str(self.root), "destinationLocal": True,
                    })
                    self.assert_error(error, UNVERIFIED_FOLDER)
                    self.assertFalse((self.root / "Box").exists())

    def test_download_directory_move_refuses_duplicate_subfolder_paths_or_ids(self):
        nested = {"Name": "nested", "Path": "parent/nested", "IsDir": True, "ID": "nested-id"}
        for duplicate in (
            {**nested, "Path": "parent//nested", "ID": "another-id"},
            {**nested, "Path": "other/nested"},
        ):
            with self.subTest(entry=duplicate):
                self.fixture.update(
                    stat={"work:Box": True},
                    scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
                    scan_recursive={"work:Box": [nested, duplicate]},
                )
                replies = self.exchange(HELLO, {
                    "op": "move", "paths": ["/Box"], "dest": str(self.root), "destinationLocal": True,
                })
                self.assertEqual(replies, [READY, {"op": "error", "message": UNVERIFIED_FOLDER}])
                self.assertTrue(all(call[0] in ("listremotes", "lsjson") for call in self.calls))

    def test_directory_move_keeps_source_if_post_move_listing_has_entries_or_stderr(self):
        shortcut = {"Name": "link", "IsDir": True, "ID": "other-dir\tlink"}
        unverified = {"Name": "nested", "IsDir": True}
        regular = {"Name": "file", "IsDir": False, "ID": "file-id"}
        for name, rows, warning in (
            ("shortcut", [shortcut], False),
            ("missing_id", [unverified], False),
            ("file", [regular], False),
            ("stderr", [], True),
        ):
            with self.subTest(name=name):
                target = self.root / name
                target.mkdir()
                self.fixture.update(
                    stat={"work:Box": True},
                    scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
                    post_move_scan=rows, post_move_warning=warning,
                )
                ready, error = self.exchange(HELLO, {
                    "op": "move", "paths": ["/Box"], "dest": str(target), "destinationLocal": True,
                    "overwrite": name == "missing_id",
                })
                self.assertEqual(ready, READY)
                self.assert_error(error, "it may still contain entries or shortcuts")
                self.assertEqual((target / "Box" / "download").read_text(), "downloaded")
                move = next(call for call in self.calls if call[0] == "move")
                self.assertTrue(all(flag in move for flag in SKIP_SHORTCUT_FLAGS))
                self.assertNotIn("--delete-empty-src-dirs", move)
                preflight, post_move = [call for call in self.calls if "--recursive" in call]
                self.assertEqual(preflight, post_move)
                self.assertTrue(all(flag in post_move for flag in (*SHORTCUT_FLAGS, "--no-modtime")))
                self.assertLess(self.calls.index(preflight), self.calls.index(move))
                parent, scan = self.calls[self.calls.index(move) + 1:]
                self.assertEqual(parent[-1], "work:")
                self.assertEqual(scan, post_move)
                self.assertFalse(any(call[0] in ("rmdirs", "rmdir") for call in self.calls))

    def test_directory_move_removes_emptied_nested_subfolders(self):
        nested = {"Name": "nested", "Path": "nested", "IsDir": True, "ID": "nested-id"}
        self.fixture.update(
            stat={"work:Box": True},
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            scan_recursive={"work:Box": [nested]}, post_move_scan=[nested],
        )
        replies = self.exchange(HELLO, {
            "op": "move", "paths": ["/Box"], "dest": str(self.root), "destinationLocal": True,
        })
        self.assertEqual(replies[-1], DONE)
        self.assertEqual(self.calls[-1][0], "rmdirs")
        self.assertTrue(all(flag in self.calls[-1] for flag in SHORTCUT_FLAGS))
        self.assertEqual(self.calls[-1][-2:], ["--", "work:Box"])

    def test_download_directory_move_rechecks_the_root_before_cleanup(self):
        folder = {"Name": "Box", "IsDir": True, "ID": "box-id"}
        for name, rows in (
            ("replaced", [{**folder, "ID": "replacement-id"}]),
            ("duplicate", [folder, {**folder, "ID": "another-id"}]),
            ("file", [{**folder, "IsDir": False}]),
            ("shortcut", [{**folder, "ID": "target-id\tlink-id"}]),
            ("missing", []),
        ):
            with self.subTest(root=name):
                target = self.root / name
                target.mkdir()
                self.fixture.update(
                    stat={"work:Box": True}, scan_parent={"work:": [folder]},
                    post_move_parent={"work:": rows}, post_move_scan=[],
                )
                replies = self.exchange(HELLO, {
                    "op": "move", "paths": ["/Box"], "dest": str(target), "destinationLocal": True,
                })
                expected = {"op": "error", "message": SOURCE_NOT_EMPTY} if rows else DONE
                self.assertEqual(replies[-1], expected)
                self.assertEqual((target / "Box" / "download").read_text(), "downloaded")
                move_index = next(index for index, call in enumerate(self.calls) if call[0] == "move")
                self.assertEqual([(call[0], call[-1]) for call in self.calls[move_index + 1:]],
                                 [("lsjson", "work:")])

    def test_download_directory_move_refuses_new_or_replaced_subfolders(self):
        nested = {"Name": "nested", "Path": "nested", "IsDir": True, "ID": "nested-id"}
        for name in ("new", "replaced"):
            with self.subTest(child=name):
                target = self.root / name
                target.mkdir()
                self.fixture.update(
                    stat={"work:Box": True},
                    scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
                    scan_recursive={"work:Box": [nested]},
                    post_move_scan=[{**nested, "Name": name, "Path": name if name == "new" else "nested",
                                     "ID": name + "-id"}],
                )
                replies = self.exchange(HELLO, {
                    "op": "move", "paths": ["/Box"], "dest": str(target), "destinationLocal": True,
                })
                self.assertEqual(replies[-1], {"op": "error", "message": SOURCE_NOT_EMPTY})
                self.assertEqual((target / "Box" / "download").read_text(), "downloaded")
                self.assertEqual(self.calls[-1][0], "lsjson")
                self.assertIn("--recursive", self.calls[-1])
                self.assertFalse(any(call[0] == "rmdirs" for call in self.calls))

    def test_directory_move_caches_parent_during_preflight_and_rechecks_it_for_each_cleanup(self):
        self.fixture.update(
            stat={"work:parent/First": True, "work:parent/Second": True},
            scan_parent={"work:parent": [
                {"Name": "First", "IsDir": True, "ID": "first-id"},
                {"Name": "Second", "IsDir": True, "ID": "second-id"},
            ]},
        )
        replies = self.exchange(HELLO, {
            "op": "move", "paths": ["/parent/First", "/parent/Second"],
            "dest": str(self.root), "destinationLocal": True,
        })
        self.assertEqual(replies[-1], DONE)
        parent_reads = [index for index, call in enumerate(self.calls) if call[-1] == "work:parent"]
        moves = [index for index, call in enumerate(self.calls) if call[0] == "move"]
        self.assertEqual(len(parent_reads), 3)
        self.assertLess(parent_reads[0], moves[0])
        self.assertEqual(parent_reads[1:], [index + 1 for index in moves])

    def test_large_same_drive_directory_move_uses_moveto_without_a_recursive_listing(self):
        rows = [
            {"Name": f"file-{n}-" + "n" * 100, "Path": f"nested/file-{n}-" + "n" * 100,
             "IsDir": False, "ID": f"file-id-{n}", "MimeType": "application/octet-stream"}
            for n in range(12_000)
        ]
        self.assertGreater(len(json.dumps(rows).encode("ascii")), 2 * 1024 * 1024)
        self.fixture.update(
            stat={"work:Box": True},
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            scan_recursive={"work:Box": rows},
        )
        replies = self.exchange(HELLO, {"op": "move", "paths": ["/Box"], "dest": "/out"})
        self.assertEqual(replies[-1], DONE)
        self.assertEqual([call for call in self.calls if call[0] == "moveto"], [
            ["moveto", "--ignore-existing", *SKIP_SHORTCUT_FLAGS, "--", "work:Box", "work:out/Box"],
        ])
        self.assertFalse(any(call[0] == "lsjson" and "--stat" not in call for call in self.calls))

    def test_same_drive_folder_move_and_rename_skip_parent_scan_without_overwrite(self):
        self.fixture.update(
            stat={"work:Box": True}, scan_warning="work:",
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
        )
        for request, target in (
            ({"op": "move", "paths": ["/Box"], "dest": "/out"}, "work:out/Box"),
            ({"op": "rename", "path": "/Box", "to": "New"}, "work:New"),
        ):
            with self.subTest(operation=request["op"]):
                replies = self.exchange(HELLO, {**request, "overwrite": False})
                self.assertEqual(replies[-1], DONE)
                self.assertIn(["moveto", "--ignore-existing", *SKIP_SHORTCUT_FLAGS, "--", "work:Box", target],
                              self.calls)
                self.assertFalse(any(call[0] == "lsjson" and "--stat" not in call for call in self.calls))

    def test_same_drive_directory_move_with_overwrite_cleans_up_an_empty_source(self):
        nested = {"Name": "nested", "Path": "nested", "IsDir": True, "ID": "nested-id"}
        self.fixture.update(
            stat={"work:Box": True, "work:out/Box": True}, keep_move_source=True,
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            scan_recursive={"work:Box": [nested]}, post_move_scan=[nested],
        )
        replies = self.exchange(HELLO, {"op": "move", "paths": ["/Box"], "dest": "/out", "overwrite": True})
        self.assertEqual(replies[-1], DONE)
        move = ["moveto", *SKIP_SHORTCUT_FLAGS, "--", "work:Box", "work:out/Box"]
        index = self.calls.index(move)
        self.assertEqual(self.calls[index - 2][-2:], ["--", "work:"])
        stat_call, parent, scan, cleanup = self.calls[index + 1:]
        self.assertEqual(stat_call, [*STAT, "--", "work:Box"])
        self.assertEqual(self.calls[index - 2:index], [parent, scan])
        self.assertIn("--recursive", scan)
        self.assertTrue(all(flag in scan and flag in cleanup for flag in SHORTCUT_FLAGS))
        self.assertEqual((cleanup[0], cleanup[-1]), ("rmdirs", "work:Box"))

    def test_same_drive_directory_move_with_overwrite_refuses_unsafe_cleanup(self):
        folder = {"Name": "Box", "IsDir": True, "ID": "box-id"}
        for name, rows, root_id in (
            ("file", [{"Name": "file", "IsDir": False, "ID": "file-id"}], "box-id"),
            ("shortcut", [{"Name": "link", "IsDir": True, "ID": "target-id\tlink-id"}], "box-id"),
            ("replaced root", [], "replacement-id"),
        ):
            with self.subTest(remaining=name):
                self.fixture.update(
                    stat={"work:Box": True, "work:out/Box": True}, keep_move_source=True,
                    scan_parent={"work:": [folder]},
                    post_move_parent={"work:": [{**folder, "ID": root_id}]}, post_move_scan=rows,
                )
                replies = self.exchange(HELLO, {
                    "op": "move", "paths": ["/Box"], "dest": "/out", "overwrite": True,
                })
                self.assertEqual(replies[-1], {"op": "error", "message": SOURCE_NOT_EMPTY})
                self.assertTrue(any(call[0] == "moveto" for call in self.calls))
                self.assertFalse(any(call[0] == "rmdirs" for call in self.calls))

    def test_same_drive_folder_move_and_rename_refuse_new_or_replaced_subfolders(self):
        nested = {"Name": "nested", "Path": "nested", "IsDir": True, "ID": "nested-id"}
        self.fixture.update(
            stat={"work:Box": True, "work:out/Box": True, "work:New": True}, keep_move_source=True,
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            scan_recursive={"work:Box": [nested]},
        )
        for request in (
            {"op": "move", "paths": ["/Box"], "dest": "/out"},
            {"op": "rename", "path": "/Box", "to": "New"},
        ):
            for child in (
                {**nested, "Name": "new", "Path": "new", "ID": "new-id"},
                {**nested, "ID": "replacement-id"},
            ):
                with self.subTest(operation=request["op"], child=child["ID"]):
                    self.fixture["post_move_scan"] = [child]
                    replies = self.exchange(HELLO, {**request, "overwrite": True})
                    self.assertEqual(replies[-1], {"op": "error", "message": SOURCE_NOT_EMPTY})
                    self.assertTrue(any(call[0] == "moveto" for call in self.calls))
                    self.assertEqual(self.calls[-1][0], "lsjson")
                    self.assertIn("--recursive", self.calls[-1])
                    self.assertFalse(any(call[0] == "rmdirs" for call in self.calls))

    def test_same_drive_overwrite_move_verifies_folders_before_moving_any_item(self):
        self.fixture.update(
            stat={"work:file": False, "work:Box": True}, scan_warning="work:Box",
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
        )
        replies = self.exchange(HELLO, {"op": "move", "paths": ["/file", "/Box"], "dest": "/out", "overwrite": True})
        self.assertEqual(replies, [READY, {"op": "error", "message": UNVERIFIED_FOLDER}])
        self.assertIn("--recursive", self.calls[-1])
        self.assertFalse(any(call[0] == "moveto" for call in self.calls))

    def test_directory_move_refuses_a_listing_with_omitted_shortcuts(self):
        self.fixture.update(
            stat={"work:Box": True},
            scan_parent={"work:": [{"Name": "Box", "IsDir": True, "ID": "box-id"}]},
            scan_warning="work:Box",
        )
        _, error = self.exchange(HELLO, {
            "op": "move", "paths": ["/Box"], "dest": str(self.root), "destinationLocal": True,
        })
        self.assert_error(error, "Could not verify")
        self.assertTrue(all(call[0] in ("listremotes", "lsjson") for call in self.calls))
        self.assertFalse((self.root / "Box").exists())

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

    def test_local_file_publish_preserves_a_file_or_symlink_created_during_download(self):
        self.fixture["stat"] = {"work:docs/a": False}
        target = self.root / "a"
        unrelated = self.root / "unrelated"
        unrelated.write_text("untouched")
        for operation in ("copy", "move"):
            for symlink in (False, True):
                with self.subTest(operation=operation, symlink=symlink):
                    race = {"target": str(target)}
                    if symlink:
                        race["symlink"] = str(unrelated)
                    self.fixture["local_race"] = race
                    _, error = self.exchange(HELLO, {"op": operation, "paths": ["/docs/a"],
                                                     "dest": str(self.root), "destinationLocal": True})
                    self.assert_error(error, "destination already exists")
                    self.assertEqual(target.is_symlink(), symlink)
                    self.assertEqual(target.read_text(), "untouched" if symlink else "concurrent")
                    self.assertEqual(unrelated.read_text(), "untouched")
                    self.assertFalse(any(call[0] == "deletefile" for call in self.calls))
                    self.assertEqual(list(self.root.glob(".flea-gdrive.*")), [])
                    target.unlink()

    def test_local_download_falls_back_when_hard_links_are_refused(self):
        import errno
        import importlib.machinery
        import importlib.util
        from unittest import mock

        loader = importlib.machinery.SourceFileLoader("flea_gdrive_run", str(RUN))
        spec = importlib.util.spec_from_loader("flea_gdrive_run", loader)
        module = importlib.util.module_from_spec(spec)
        loader.exec_module(module)

        staged = self.root / "staged"
        staged.write_text("fat-payload")
        mtime_ns = 1700000000_000000000
        os.utime(staged, ns=(mtime_ns, mtime_ns))
        target = self.root / "final.txt"
        with mock.patch("os.link", side_effect=OSError(errno.EPERM, "Operation not permitted")):
            module.publish_new_file(str(staged), str(target))
        self.assertEqual(target.read_text(), "fat-payload")
        self.assertEqual(target.lstat().st_mtime_ns, mtime_ns)
        self.assertFalse(staged.exists())

        staged.write_text("second")
        with mock.patch("os.link", side_effect=OSError(errno.EOPNOTSUPP, "Not supported")):
            with self.assertRaises(module.OperationError) as ctx:
                module.publish_new_file(str(staged), str(target))
        self.assertIn("destination already exists", str(ctx.exception).lower())
        self.assertEqual(target.read_text(), "fat-payload")

        unrelated = self.root / "keep"
        unrelated.write_text("keep")
        link_target = self.root / "sym.txt"
        link_target.symlink_to(unrelated)
        with mock.patch("os.link", side_effect=OSError(errno.EPERM, "Operation not permitted")):
            with self.assertRaises(module.OperationError) as ctx:
                module.publish_new_file(str(staged), str(link_target))
        self.assertIn("destination already exists", str(ctx.exception).lower())
        self.assertTrue(link_target.is_symlink())
        self.assertEqual(unrelated.read_text(), "keep")

        # When neither os.link nor renameat2(RENAME_NOREPLACE) is supported, fail closed without creating target.
        unsupported_target = self.root / "unsupported.txt"
        with (
            mock.patch("os.link", side_effect=OSError(errno.EOPNOTSUPP, "Not supported")),
            mock.patch.object(module, "rename_noreplace", return_value=False),
        ):
            with self.assertRaises(module.OperationError) as ctx:
                module.publish_new_file(str(staged), str(unsupported_target))
        self.assertIn("cannot safely create new files", str(ctx.exception).lower())
        self.assertFalse(unsupported_target.exists())

        # Verify rename_noreplace returns False on unsupported errno and raises OSError on unexpected errno.
        for err_no, expect_false in ((errno.ENOSYS, True), (errno.EOPNOTSUPP, True), (errno.EACCES, False)):
            fake_libc = mock.Mock()
            fake_libc.renameat2 = mock.Mock(return_value=-1)
            with (
                mock.patch("ctypes.CDLL", return_value=fake_libc),
                mock.patch("ctypes.get_errno", return_value=err_no),
            ):
                if expect_false:
                    self.assertFalse(module.rename_noreplace(str(staged), str(unsupported_target)))
                else:
                    with self.assertRaises(OSError) as err_ctx:
                        module.rename_noreplace(str(staged), str(unsupported_target))
                    self.assertEqual(err_ctx.exception.errno, err_no)

    def test_download_move_refuses_delete_when_remote_source_is_replaced(self):
        source = "work:docs/a"
        original = {"ID": "file-id", "ModTime": "2026-12-17T00:00:00Z", "Size": 10,
                    "Hashes": {"md5": "old"}}
        for field, value, date_option in (
            ("ID", "id-replacement", None),
            ("ModTime", "2026-12-17T00:05:00Z", "created"),
            ("ModTime", "2026-12-17T00:05:00Z", "shared"),
            ("Hashes", {"md5": "new"}, None),
        ):
            with self.subTest(field=field, date_option=date_option):
                target = self.root / "a"
                self.fixture = {
                    "remotes": "work:  drive\n",
                    "stat": {source: False},
                    "stat_meta": {source: original},
                    "replace_source": {"path": source, "meta": {**original, field: value}},
                    "date_option": date_option,
                    "legacy_drive_flags": date_option == "shared",
                }
                _, error = self.exchange(HELLO, {"op": "move", "paths": ["/docs/a"],
                                                 "dest": str(self.root), "destinationLocal": True})
                self.assert_error(error, "source changed during the move")
                self.assertEqual(target.read_text(), "downloaded")
                stats = [call for call in self.calls if call[0] == "lsjson"]
                self.assertEqual(stats, [[*STAT, "--hash", "--", source]] * 2)
                self.assertFalse(any(call[0] == "deletefile" for call in self.calls))
                target.unlink()

    def test_local_directory_removes_empty_reservation_on_failure(self):
        self.fixture.update(stat={"work:docs/a": True}, fail="copy")
        _, error = self.exchange(HELLO, {"op": "copy", "paths": ["/docs/a"], "dest": str(self.root),
                                         "destinationLocal": True})
        self.assert_error(error, "rclone copy failed")
        self.assertFalse((self.root / "a").exists())

    def test_local_directory_transfer_does_not_follow_a_replacement_symlink(self):
        target = self.root / "a"
        unrelated = self.root / "unrelated"
        unrelated.mkdir()
        self.fixture.update(stat={"work:docs/a": True}, swap_directory=str(target))
        _, error = self.exchange(HELLO, {"op": "copy", "paths": ["/docs/a"], "dest": str(self.root),
                                         "destinationLocal": True})
        self.assert_error(error, "destination already exists")
        self.assertTrue(target.is_symlink())
        self.assertEqual(list(unrelated.iterdir()), [])
        self.assertEqual((self.root / "reserved" / "download").read_text(), "downloaded")

    def test_remote_transfers_and_rename_report_a_destination_created_after_stat(self):
        requests = [
            {"op": "copy", "paths": ["/docs/a"], "dest": "/dest"},
            {"op": "move", "paths": ["/docs/a"], "dest": "/dest"},
            {"op": "rename", "path": "/docs/a", "to": "b"},
        ]
        for request, target in zip(requests, ("work:dest/a", "work:dest/a", "work:docs/b")):
            with self.subTest(operation=request["op"]):
                self.fixture.update(stat={"work:docs/a": False}, remote_race=target,
                                    remote_files={"work:docs/a": "source"})
                _, error = self.exchange(HELLO, request)
                self.assert_error(error, "destination already exists")
                transfer = next(call for call in self.calls if call[0] in ("copyto", "moveto"))
                self.assertIn("--ignore-existing", transfer)
                self.assertLess(self.calls.index([*STAT, "--", target]), self.calls.index(transfer))
                if transfer[0] == "moveto":
                    self.assertNotIn("--error-on-no-transfer", transfer)
                    self.assertEqual(self.calls[self.calls.index(transfer) + 1:], [
                        [*STAT, "--", "work:docs/a"],
                        [*STAT, "--", target],
                    ])
                # Sample input: {"remote_files":{"work:docs/a":"source","work:dest/a":"concurrent"}}
                state = json.loads((self.root / "fixture.json").read_text())
                self.assertEqual(state["remote_files"], {"work:docs/a": "source", target: "concurrent"})

    def test_transfer_refuses_self_and_descendant_even_with_overwrite(self):
        self.fixture["stat"] = {"work:Docs": True}
        for operation in ("copy", "move"):
            for dest in ("/", "/Docs", "///Docs//child///"):
                with self.subTest(operation=operation, dest=dest):
                    _, error = self.exchange(HELLO, {"op": operation, "paths": ["/Docs"],
                                                    "dest": dest, "overwrite": True})
                    self.assert_error(error, "itself or its own descendant")
                    self.assertEqual(self.calls, [LIST_REMOTES, [*STAT, "--", "work:Docs"]])

    def test_delete_chooses_file_or_directory_and_refuses_root(self):
        self.fixture["stat"] = {"work:a": False, "work:Docs": True}
        self.assertEqual(self.exchange(HELLO, {"op": "delete", "paths": ["/a", "/Docs"]}), [READY, DONE])
        self.assertEqual(self.calls, [
            LIST_REMOTES,
            [*STAT, "--", "work:a"], ["deletefile", "--", "work:a"],
            [*STAT, "--", "work:Docs"], ["purge", "--", "work:Docs"],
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
        self.assertEqual(self.calls[-1], [*STAT, "--", "work:new"])
        self.fixture["fail"] = "moveto"
        self.fixture["stat"] = {"work:a": False}
        _, error = self.exchange(HELLO, {**rename, "overwrite": True})
        self.assert_error(error, "rclone moveto failed")
        self.assertNotIn("sensitive-token", error["message"])


if __name__ == "__main__":
    unittest.main()
