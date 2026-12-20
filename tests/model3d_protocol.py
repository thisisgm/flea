import atexit
import binascii
import collections
import hashlib
import json
import os
from pathlib import Path
import queue
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import zipfile
import zlib

built_binary = Path(sys.argv[1]).resolve(strict=True)
assert built_binary.is_file(), f"required current backend executable is missing: {built_binary}"
parent = Path(sys.argv[3]).resolve(strict=True)
root = Path(tempfile.mkdtemp(prefix="model3d-protocol.", dir=parent))
assert root.is_absolute() and root.is_relative_to(parent)
marker = root / ".flea-test-sandbox"
marker.write_text("3D protocol integration sandbox\n")
REPLY_TIMEOUT_S = 30
STDERR_LINES_KEPT = 200


# Every exit path removes the sandbox, checked absolute, marked and inside the parent it was made in.
def remove_root():
    assert str(root) and root.is_absolute() and root.is_relative_to(parent) and root != parent and marker.is_file()
    shutil.rmtree(root)


atexit.register(remove_root)


def owned(name):
    path = root / name
    assert marker.is_file() and path.is_absolute() and path.is_relative_to(root) and ".." not in path.parts
    return path


# The installed backend's mode is required by the worker executable bind.
binary = owned("flea")
shutil.copyfile(built_binary, binary)
binary.chmod(0o700)


# The thumbnail cache names an entry by the MD5 of the file's URI, under fail/flea or large.
def cache_entry(kind, path):
    return owned("cache/thumbnails") / kind / (hashlib.md5(path.as_uri().encode()).hexdigest() + ".png")


def png(width, height, stream=None):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", binascii.crc32(kind + data))
    if stream is None:
        row = b"\0" + b"\x18\x78\x90\xff" * width
        stream = zlib.compress(row * height)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)) + chunk(b"IDAT", stream) + chunk(b"IEND", b"")


# Sample input: b'FL3D\x01\0\0\0', u32le JSON length, JSON summary, then the model records.
def summary(path):
    data = path.read_bytes()
    assert data[:8] == b"FL3D\x01\0\0\0"
    count = struct.unpack_from("<I", data, 8)[0]
    return json.loads(data[12:12 + count])


def sandbox_available():
    if not shutil.which("bwrap") or not shutil.which("prlimit"):
        return False
    argv = ["bwrap", "--unshare-all", "--die-with-parent", "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64", "--symlink", "usr/bin", "/bin", "--proc", "/proc", "--dev", "/dev", "--", "/usr/bin/true"]
    result = subprocess.run(argv, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=10)
    return result.returncode == 0


class Session:
    def __init__(self, path=None, providers=None):
        home = owned("home")
        home.mkdir(exist_ok=True)
        runtime = owned("runtime")
        runtime.mkdir(mode=0o700, exist_ok=True)
        environment = {"PATH": path if path is not None else os.defpath, "HOME": str(home), "XDG_CACHE_HOME": str(owned("cache")), "XDG_RUNTIME_DIR": str(runtime), "XDG_CONFIG_HOME": str(owned("config")), "XDG_DATA_HOME": str(owned("data")), "XDG_DATA_DIRS": str(providers or owned("system-data"))}
        self.child = subprocess.Popen([str(binary), "--backend"], env=environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.lines = queue.Queue()
        self.errors = collections.deque(maxlen=STDERR_LINES_KEPT)
        threading.Thread(target=self.read, daemon=True).start()
        threading.Thread(target=self.drain, daemon=True).start()

    def read(self):
        for line in self.child.stdout:
            self.lines.put(json.loads(line))

    # Backend stderr is read as it comes, so a full pipe never blocks the backend; the tail explains a missing reply.
    def drain(self):
        for line in self.child.stderr:
            self.errors.append(line)

    def ask(self, command, kind, token=None):
        self.child.stdin.write(json.dumps(command) + "\n")
        self.child.stdin.flush()
        while True:
            try:
                result = self.lines.get(timeout=REPLY_TIMEOUT_S)
            except queue.Empty:
                raise AssertionError(f"no {kind} reply within {REPLY_TIMEOUT_S} s; backend stderr tail:\n{''.join(self.errors)}") from None
            if result.get("t") == kind and result.get("thumbToken") == token:
                return result

    def close(self):
        self.child.stdin.write('{"c":"quit"}\n')
        self.child.stdin.flush()
        try:
            self.child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.child.kill()
            self.child.wait()


if sys.argv[2] == "missing-sandbox":
    empty = owned("empty-path")
    empty.mkdir()
    path = owned("part.obj")
    path.write_text("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
    session = Session(str(empty))
    try:
        result = session.ask({"c": "model3d", "slot": "look", "token": 1, "path": str(path)}, "model3d")
        assert result["state"] == "failed", result
        assert "bwrap and prlimit" in result["reason"], result
        assert not list(owned("cache/thumbnails/flea-3d").glob("*.3d"))
    finally:
        session.close()
else:
    if not sandbox_available():
        print("SKIP model3d_protocol_real_sandbox_model_facts_and_existing_thumbnail_cache: bwrap/prlimit cannot run here", file=sys.stderr)
        sys.exit(0)
    path = owned("kit.3mf")
    model = "<model><resources><object id='1'><mesh><vertices><vertex x='0' y='0' z='0'/><vertex x='1' y='0' z='0'/><vertex x='0' y='1' z='0'/><vertex x='0' y='0' z='1'/></vertices><triangles><triangle v1='0' v2='2' v3='1'/><triangle v1='0' v2='1' v3='3'/><triangle v1='0' v2='3' v3='2'/><triangle v1='1' v2='2' v3='3'/></triangles></mesh></object></resources><build><item objectid='1'/><item objectid='1'/></build></model>"
    plates = "<config><plate><metadata key='plater_id' value='1'/><model_instance><metadata key='object_id' value='1'/><metadata key='instance_id' value='0'/></model_instance></plate><plate><metadata key='plater_id' value='2'/><model_instance><metadata key='object_id' value='1'/><metadata key='instance_id' value='1'/></model_instance></plate></config>"
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("3D/3dmodel.model", model)
        archive.writestr("Metadata/model_settings.config", plates)
        archive.writestr("Metadata/thumbnail.png", png(31, 19))
    bare = owned("bare.3mf")
    with zipfile.ZipFile(bare, "w") as archive:
        archive.writestr("3D/3dmodel.model", model)
    broken = owned("broken.3mf")
    with zipfile.ZipFile(broken, "w") as archive:
        archive.writestr("3D/3dmodel.model", model)
        archive.writestr("Metadata/thumbnail.png", png(64, 64, stream=b"not zlib"))
    from thumbnail_model_fixtures import make_fixtures
    fixtures = make_fixtures(root)
    unreadable = owned("unreadable.stl")
    unreadable.write_bytes(owned("ascii.stl").read_bytes())
    malformed = owned("malformed.stl")
    malformed.write_bytes(b"broken STL")
    exact_names = {}
    for fixture in ("ascii.stl", "part.qoi", "part.webp", "ambiguous.g"):
        raw_name = fixture.encode().replace(b".", b"\xff.", 1)
        exact = owned(os.fsdecode(raw_name))
        exact.write_bytes(owned(fixture).read_bytes())
        wire_name = raw_name.decode(errors="replace") + "\0" + raw_name.hex()
        exact_names[wire_name] = (exact, fixtures[fixture])
    session = Session()
    try:
        rows = session.ask({"c": "list", "path": str(root), "first": 100}, "rows")["rows"]
        row = next(i for i, item in enumerate(rows) if item["n"] == path.name)
        assert rows[row]["t"] is True
        assert session.ask({"c": "thumb", "rows": [row], "cacheOnly": True}, "thumbed")["file"] == ""
        ready = session.ask({"c": "model3d", "slot": "look", "token": 7, "path": str(path)}, "model3d")
        assert ready["state"] == "ready" and ready["token"] == 7, ready
        file = Path(ready["file"])
        assert file.is_relative_to(root)
        facts = summary(file)
        assert facts["facts"]["objects"] == 2 and facts["facts"]["plates"] == 2, facts
        assert facts["facts"]["open_edges"] == 0, facts
        assert Path(ready["thumbnail"]).is_relative_to(root)
        thumb = session.ask({"c": "thumb", "rows": [row]}, "thumbed")
        image = Path(thumb["file"])
        assert image.is_file() and image.is_relative_to(root), thumb
        data = image.read_bytes()
        assert data[:8] == b"\x89PNG\r\n\x1a\n"
        assert struct.unpack_from(">II", data, 16) == (31, 19)
        assert b"Thumb::URI\0" + path.as_uri().encode() in data
        before = image.stat()
        cached = session.ask({"c": "thumb", "rows": [row]}, "thumbed")
        assert cached["file"] == str(image), cached
        after = image.stat()
        assert (after.st_ino, after.st_mtime_ns) == (before.st_ino, before.st_mtime_ns)
        assert session.ask({"c": "model3d", "slot": "look", "token": 8, "path": str(path)}, "model3d")["file"] == str(file)
        path.write_bytes(b"broken")
        failed = session.ask({"c": "model3d", "slot": "look", "token": 9, "path": str(path)}, "model3d")
        assert failed["state"] == "failed" and failed["message"] == "This file cannot be previewed."
        assert session.ask({"c": "model3d", "slot": "look", "token": 10, "cancel": True}, "model3d")["state"] == "cancelled"
        for project in (bare, broken):
            project_row = next(i for i, item in enumerate(rows) if item["n"] == project.name)
            assert rows[project_row]["t"] is True
            rendered = session.ask({"c": "thumb", "rows": [project_row]}, "thumbed")
            data = Path(rendered["file"]).read_bytes()
            assert struct.unpack_from(">II", data, 16) == (256, 256)
    finally:
        session.close()

    def check_fixture(session, rows, name, dimensions):
        row = next(i for i, item in enumerate(rows) if item["n"] == name)
        assert rows[row].get("t", False) == (name != "ambiguous.g"), rows[row]
        reply = session.ask({"c": "thumb", "rows": [row]}, "thumbed")
        if dimensions is None:
            assert not reply["file"], reply
        else:
            data = Path(reply["file"]).read_bytes()
            assert data.startswith(b"\x89PNG\r\n\x1a\n")
            assert struct.unpack_from(">II", data, 16) == dimensions, (name, reply)
            assert b"Thumb::URI\0" + owned(name).as_uri().encode() in data

    session = Session()
    try:
        rows = session.ask({"c": "list", "path": str(root), "first": 100}, "rows")["rows"]
        for name, dimensions in fixtures.items():
            check_fixture(session, rows, name, dimensions)
        assert b"X-Flea-Table\0" in cache_entry("fail/flea", owned("over-triangles.stl")).read_bytes()
    finally:
        session.close()

    session = Session()
    try:
        rows = session.ask({"c": "list", "path": str(root), "first": 100}, "rows")["rows"]
        indexed = {item["n"]: i for i, item in enumerate(rows)}
        for name, (exact, dimensions) in exact_names.items():
            row = indexed[name]
            assert rows[row].get("t", False) == (dimensions is not None), rows[row]
            for tag in (None, name):
                request = {"c": "thumb", "rows": [row], "refresh": True}
                if tag:
                    request.update(thumbToken=tag, thumbPath=f"{root}/{name}", thumbListing=1)
                reply = session.ask(request, "thumbed", token=tag)
                if tag:
                    assert reply["thumbPath"] == request["thumbPath"] and reply["thumbListing"] == 1
                if dimensions is None:
                    assert not reply["file"], reply
                    assert not cache_entry("fail/flea", exact).exists()
                    continue
                data = Path(reply["file"]).read_bytes()
                assert struct.unpack_from(">II", data, 16) == dimensions, reply
                assert b"Thumb::URI\0" + exact.as_uri().encode() in data

        if os.geteuid() != 0:
            row = indexed[unreadable.name]
            mtime = unreadable.stat().st_mtime_ns
            unreadable.chmod(0)
            assert not os.access(unreadable, os.R_OK)
            assert not session.ask({"c": "thumb", "rows": [row]}, "thumbed")["file"]
            assert not cache_entry("fail/flea", unreadable).exists()
            unreadable.chmod(0o600)
            assert unreadable.stat().st_mtime_ns == mtime
            assert Path(session.ask({"c": "thumb", "rows": [row]}, "thumbed")["file"]).is_file()
        else:
            print("SKIP unreadable STL case: requires a non-root test user", file=sys.stderr)
        assert not session.ask({"c": "thumb", "rows": [indexed[malformed.name]]}, "thumbed")["file"]
        assert cache_entry("fail/flea", malformed).is_file()

        # These files were refused in the prior visit. A second decode would replace each marker.
        for name in ("bad.qoi", "bad.webp"):
            source = owned(name)
            marker_file = cache_entry("fail/flea", source)
            before = marker_file.stat()
            data = marker_file.read_bytes()
            assert b"Thumb::URI\0" + source.as_uri().encode() in data
            assert b"Thumb::MTime\0" + str(int(source.stat().st_mtime)).encode() in data
            assert not session.ask({"c": "thumb", "rows": [indexed[name]], "refresh": True}, "thumbed")["file"]
            after = marker_file.stat()
            assert (before.st_ino, before.st_mtime_ns) == (after.st_ino, after.st_mtime_ns)
    finally:
        session.close()

    def provider(parent, width):
        directory = owned(parent)
        specs = directory / "thumbnailers"
        specs.mkdir(parents=True)
        program = directory / "provider"
        program.write_text(
            "#!/usr/bin/python3\nfrom pathlib import Path\nimport sys\n"
            f"assert not Path({str(marker)!r}).exists()\n"
            f"Path(sys.argv[1]).write_bytes({png(width, 9)!r})\n"
        )
        program.chmod(0o700)
        (specs / "3mf.thumbnailer").write_text(
            f"[Thumbnailer Entry]\nExec={json.dumps(str(program))} %o\nMimeType=model/3mf;\n"
        )
        return directory

    system = provider("system-data", 23)
    for name, width in (("system.3mf", 23), ("user.3mf", 17)):
        if width == 17:
            provider("data", width)
        # A configured project provider wins even when the source holds an embedded image.
        owned(name).write_bytes(bare.read_bytes())
        with zipfile.ZipFile(owned(name), "a") as archive:
            archive.writestr("Metadata/thumbnail.png", png(31, 19))
        session = Session(providers=system)
        try:
            rows = session.ask({"c": "list", "path": str(root), "first": 100}, "rows")["rows"]
            check_fixture(session, rows, name, (width, 9))
        finally:
            session.close()
