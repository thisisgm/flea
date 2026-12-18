"""Drive the shipped plugin examples through their actual line protocol."""
import contextlib
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / "examples/plugins/file-icons"))
from iconsets import AUTO_ICONS  # noqa: E402


@contextlib.contextmanager
def fixture():
    root = pathlib.Path(tempfile.mkdtemp(prefix="flea-plugin-examples-", dir="/tmp"))
    marker = root / ".flea-test-sandbox"
    marker.write_text("plugin example fixture\n")
    try:
        yield root
    finally:
        if (root.is_absolute() and str(root) and root.parent == pathlib.Path("/tmp")
                and root.name.startswith("flea-plugin-examples-") and marker.is_file()):
            shutil.rmtree(root)
        else:
            raise RuntimeError("refused unmarked plugin example cleanup")


# Sample input: {b"info": {b"name": b"fixture", b"length": 1}}.
def encode(value):
    if isinstance(value, int):
        return b"i" + str(value).encode() + b"e"
    if isinstance(value, bytes):
        return str(len(value)).encode() + b":" + value
    if isinstance(value, list):
        return b"l" + b"".join(map(encode, value)) + b"e"
    return b"d" + b"".join(encode(key) + encode(item) for key, item in sorted(value.items())) + b"e"


def exchange(plugin, requests):
    result = subprocess.run(
        ["python3", "-B", str(ROOT / "examples/plugins" / plugin)],
        input="\n".join(map(json.dumps, requests)) + "\n",
        capture_output=True, text=True, timeout=5, check=True,
    )
    return result.stdout.splitlines()


class Examples(unittest.TestCase):
    def test_corrupt_torrent_answers_error_without_ending_the_process(self):
        for data in [b"dle0:e", b"d4:infod5:filesi1eee"]:
            with self.subTest(data=data), fixture() as root:
                torrent = root / "corrupt.torrent"
                torrent.write_bytes(data)
                lines = exchange("torrent-preview/preview.py", [
                    {"op": "hello", "protocolVersion": 1},
                    {"op": "preview", "path": str(torrent)},
                    {"op": "hello", "protocolVersion": 1},
                ])
                self.assertEqual([json.loads(line)["op"] for line in lines], ["ready", "error", "ready"])

    def test_torrent_preview_bounds_serialized_ascii_and_unicode_messages(self):
        for name in ["a" * 400, "海" * 80]:
            with self.subTest(name=name[:4]), fixture() as root:
                torrent = root / "fixture.torrent"
                torrent.write_bytes(encode({b"info": {
                    b"name": b"fixture",
                    b"files": [{b"length": 1, b"path": [(str(i) + name).encode()]} for i in range(200)],
                }}))
                lines = exchange("torrent-preview/preview.py", [
                    {"op": "hello", "protocolVersion": 1},
                    {"op": "preview", "path": str(torrent)},
                ])
                self.assertEqual(len(lines), 2)
                self.assertLessEqual(len(lines[1].encode()), 65536)
                reply = json.loads(lines[1])
                self.assertEqual(reply["op"], "preview")
                self.assertTrue(reply["text"].startswith("fixture\n200 files"))
                self.assertTrue(reply["text"].endswith("\n[Preview truncated]"))

    def test_deleted_virtual_directory_cannot_be_listed(self):
        lines = exchange("virtual-place/bin/run", [
            {"op": "hello", "protocolVersion": 1},
            {"op": "delete", "paths": ["/Photos"]},
            {"op": "list", "path": "/Photos"},
            {"op": "list", "path": "/"},
        ])
        replies = list(map(json.loads, lines))
        self.assertEqual(replies[1], {"op": "done"})
        self.assertEqual(replies[2]["op"], "error")
        self.assertEqual([row["name"] for row in replies[3]["entries"]], ["notes.txt"])

    def test_deleting_parent_and_child_never_recreates_the_parent(self):
        lines = exchange("virtual-place/bin/run", [
            {"op": "hello", "protocolVersion": 1},
            {"op": "delete", "paths": ["/Photos", "/Photos/lake.png"]},
            {"op": "list", "path": "/Photos"},
        ])
        self.assertEqual(json.loads(lines[-1])["op"], "error")

    def test_file_icons_example_reads_default_and_desktop_mimeapps(self):
        plugin = str(ROOT / "examples/plugins/file-icons/plugin.py")

        def run_plugin(messages, env):
            result = subprocess.run(
                ["python3", "-B", plugin],
                input="\n".join(map(json.dumps, messages)) + "\n",
                capture_output=True, text=True, timeout=5, check=True, env=env,
            )
            return result.stdout.splitlines()

        with fixture() as root:
            config = root / "config"
            user_apps = root / "user-data/applications"
            sys_apps = root / "sys-data/applications"
            config.mkdir(parents=True)
            user_apps.mkdir(parents=True)
            sys_apps.mkdir(parents=True)
            (user_apps / "custom.desktop").write_text("[Desktop Entry]\nIcon=custom-app-icon\n")
            (user_apps / "hidden.desktop").write_text("[Desktop Entry]\nHidden=true\nIcon=should-hide\n")
            (sys_apps / "hidden.desktop").write_text("[Desktop Entry]\nIcon=lower-should-be-shadowed\n")
            (user_apps / "badicon.desktop").write_text("[Desktop Entry]\nIcon=bad\x07icon\n")
            (config / "mimeapps.list").write_text(
                "[Default Applications]\n"
                "image/svg+xml=custom.desktop;\n"
                "application/pdf=hidden.desktop;\n"
                "not a mime=custom.desktop;\n"
                "text/plain=badicon.desktop;\n"
            )
            env = {
                "PATH": "/usr/bin:/bin",
                "HOME": str(root),
                "XDG_CONFIG_HOME": str(config),
                "XDG_DATA_HOME": str(root / "user-data"),
                "XDG_DATA_DIRS": str(root / "sys-data"),
            }
            # Automatic answers the Icon Naming Spec names; default apps win over them, and settings switch live.
            lines = run_plugin([
                {"op": "hello", "protocolVersion": 1, "settings": {"useDesktopApps": False}},
                {"op": "file-icons"},
                {"op": "settings", "settings": {"useDesktopApps": True}},
                {"op": "file-icons"},
                {"op": "settings", "settings": {"preset": "desktop-apps"}},
                {"op": "file-icons"},
            ], env)
            replies = list(map(json.loads, lines))
            self.assertEqual(replies[0]["op"], "ready")
            self.assertEqual(replies[1], {"op": "file-icons", "icons": AUTO_ICONS})
            self.assertEqual(replies[2], {"op": "done"})
            self.assertEqual(replies[3], {"op": "file-icons", "icons": {"image/svg+xml": "custom-app-icon"} | AUTO_ICONS})
            self.assertEqual(list(replies[3]["icons"])[:2], ["inode/directory", "image/svg+xml"],
                             "the folder comes first, then default apps before the set's file icons")
            self.assertEqual(replies[5], {"op": "file-icons", "icons": {"image/svg+xml": "custom-app-icon"}})

            # The desktop-apps set with no resolvable entries returns an empty map.
            empty_env = {
                "PATH": "/usr/bin:/bin",
                "HOME": str(root / "empty"),
                "XDG_CONFIG_HOME": str(root / "empty/config"),
                "XDG_DATA_HOME": str(root / "empty/data"),
                "XDG_DATA_DIRS": str(root / "empty/sys"),
            }
            empty_lines = run_plugin([
                {"op": "hello", "protocolVersion": 1, "settings": {"preset": "desktop-apps"}},
                {"op": "file-icons"},
            ], empty_env)
            self.assertEqual(json.loads(empty_lines[1]), {"op": "file-icons", "icons": {}})

            # Large desktop mapping with long icon paths must stay within the 64 KiB transport cap.
            large_config = root / "large-config"
            large_apps = root / "large-data/applications"
            large_config.mkdir(parents=True)
            large_apps.mkdir(parents=True)
            long_icon = "/icons/" + ("a" * 100) + "/viewer.svg"
            (large_apps / "viewer.desktop").write_text(f"[Desktop Entry]\nIcon={long_icon}\n")
            mime_lines = ["[Default Applications]"] + [
                f"application/x-type{index}=viewer.desktop;" for index in range(600)
            ]
            (large_config / "mimeapps.list").write_text("\n".join(mime_lines) + "\n")
            large_env = {
                "PATH": "/usr/bin:/bin",
                "HOME": str(root),
                "XDG_CONFIG_HOME": str(large_config),
                "XDG_DATA_HOME": str(root / "large-data"),
                "XDG_DATA_DIRS": str(root / "large-data"),
            }
            large_lines = run_plugin([
                {"op": "hello", "protocolVersion": 1, "settings": {"useDesktopApps": True}},
                {"op": "file-icons"},
            ], large_env)
            raw_line = large_lines[1]
            self.assertLessEqual(len((raw_line + "\n").encode("utf-8")), 65536)
            large_reply = json.loads(raw_line)
            self.assertEqual(large_reply["op"], "file-icons")
            self.assertGreater(len(large_reply["icons"]), 100)
            self.assertLess(len(large_reply["icons"]), 600)
            self.assertEqual(large_reply["icons"]["application/x-type0"], long_icon)

            # Short entries under 64 KiB still stop at the 1,024-entry protocol cap.
            cap_config = root / "cap-config"
            cap_apps = root / "cap-data/applications"
            cap_config.mkdir(parents=True)
            cap_apps.mkdir(parents=True)
            (cap_apps / "s.desktop").write_text("[Desktop Entry]\nIcon=a\n")
            cap_lines_in = ["[Default Applications]"] + [
                f"x-t/a{index}=s.desktop;" for index in range(1050)
            ]
            (cap_config / "mimeapps.list").write_text("\n".join(cap_lines_in) + "\n")
            cap_env = {
                "PATH": "/usr/bin:/bin",
                "HOME": str(root),
                "XDG_CONFIG_HOME": str(cap_config),
                "XDG_DATA_HOME": str(root / "cap-data"),
                "XDG_DATA_DIRS": str(root / "cap-data"),
            }
            cap_lines = run_plugin([
                {"op": "hello", "protocolVersion": 1, "settings": {"useDesktopApps": True}},
                {"op": "file-icons"},
            ], cap_env)
            cap_raw = cap_lines[1]
            self.assertLess(len((cap_raw + "\n").encode("utf-8")), 65536)
            cap_reply = json.loads(cap_raw)
            self.assertEqual(cap_reply["op"], "file-icons")
            self.assertEqual(len(cap_reply["icons"]), 1024)
            self.assertEqual(cap_reply["icons"]["x-t/a0"], "a")
            self.assertEqual(cap_reply["icons"]["inode/directory"], "folder", "1,050 defaults never crowd the folder out")


if __name__ == "__main__":
    unittest.main()
