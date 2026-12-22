"""Isolated rclone stub and protocol fixtures for the cloud drive suites."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import threading

# Serializes fixture executable writes against fork/exec across worker threads so no forked child inherits a writable fd (ETXTBSY).
_EXEC_LOCK = threading.Lock()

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
        with _EXEC_LOCK:
            plugin = shutil.copytree(PLUGINS / folder, root / "installed")
            (root / "python3").symlink_to(sys.executable)
            stub = root / "rclone"
            stub.write_text(STUB)
            stub.chmod(0o755)
        (root / "state").write_text(json.dumps(data))
        for request in requests:
            if request.get("destinationLocal"):
                request["dest"] = str(root)
        payload = "".join(json.dumps(request) + "\n" for request in requests)
        with _EXEC_LOCK:
            process = subprocess.Popen(
                [plugin / "bin/run"], cwd=root, env={"PATH": str(root), "LC_ALL": "C"},
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                text=True,
            )
        try:
            stdout, stderr = process.communicate(payload, timeout=25)
        except subprocess.TimeoutExpired:
            process.kill()
            process.communicate()
            raise
        if process.returncode != 0:
            raise subprocess.CalledProcessError(
                process.returncode, [plugin / "bin/run"], stdout, stderr
            )
        if stderr:
            raise AssertionError(stderr)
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
        replies = [json.loads(line) for line in stdout.splitlines()]
        return replies, calls
