"""Loopback TLS, installer harness and release archive fixtures for install-sh.py."""
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import platform
import shutil
import ssl
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest


ARCH = platform.machine()
INSTALLER = Path(__file__).resolve().parents[1] / "packaging/install.sh"
CHECKSUM_PATH = "/releases/latest/download/SHASUMS256.txt"
LONG_NAME = "x" * 100
DRIP_CHUNK_BYTES = 2048
DRIP_INTERVAL_SEC = 0.25
DRIP_CHUNKS = 16


class InstallerTestCase(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory(prefix="flea-install-tls.")
        cls.addClassCleanup(temp.cleanup)
        cls.cert, cls.tls = release_tls(Path(temp.name))

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="flea-install-test.")
        self.addCleanup(temp.cleanup)
        self.temp = Path(temp.name)
        (self.temp / ".flea-test-sandbox").touch()
        self.server = self.start_server(self.tls)
        self.base = f"https://127.0.0.1:{self.server.server_port}/releases"
        self.env = {
            "HOME": str(self.temp / "home"),
            "XDG_DATA_HOME": str(self.temp / "data"),
            "FLEA_BIN_DIR": str(self.temp / "bin"),
            "TMPDIR": str(self.temp / "tmp"),
            "FLEA_INSTALL_BASE_URL": self.base,
            "FLEA_INSTALL_ALLOW_NIXOS": "1",
            "CURL_CA_BUNDLE": str(self.cert),
            "PATH": os.environ["PATH"],
            "LC_ALL": "C",
            "PYTHONDONTWRITEBYTECODE": "1",
        }
        Path(self.env["TMPDIR"]).mkdir()
        self.data = Path(self.env["XDG_DATA_HOME"]) / "flea"
        self.bin = Path(self.env["FLEA_BIN_DIR"])
        self.current = self.data / "current"
        self.launcher = self.bin / "flea"

    def start_server(self, tls=None):
        server = ReleaseServer(tls)
        worker = threading.Thread(target=server.serve_forever, args=(0.02,), daemon=True)
        worker.start()
        self.addCleanup(server.server_close)
        self.addCleanup(worker.join)
        self.addCleanup(server.shutdown)
        self.addCleanup(server.stop_transfer.set)
        return server

    def install(self, *args, error=None, timeout=20, **env):
        result = subprocess.run(
            [INSTALLER, *args], env=self.env | env, capture_output=True, text=True, timeout=timeout,
        )
        self.assertNotIn("DeprecationWarning", result.stderr)
        if error:
            self.assertNotEqual(result.returncode, 0, result.stdout)
            self.assertIn(error, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(list(self.temp.rglob(".flea-install.*")), [])
        self.assertEqual(list(Path(self.env["TMPDIR"]).iterdir()), [])
        return result

    def assert_curl_timing_flags(self, argv, connect, max_time, speed_limit, speed_time, path):
        self.assertEqual(argv[:-3], [
            "--disable", "--fail", "--silent", "--show-error", "--location",
            "--proto", "=https", "--proto-redir", "=https",
            "--connect-timeout", str(connect),
            "--max-time", str(max_time),
            "--speed-limit", str(speed_limit),
            "--speed-time", str(speed_time),
            "--output",
        ])
        self.assertTrue(argv[-3], f"empty output path: {argv!r}")
        self.assertEqual(argv[-2:], ["--", f"{self.base}{path.removeprefix('/releases')}"])

    def stage_bundled_plugins(self):
        repo = INSTALLER.parents[1]
        staged = self.temp / "bundled"
        subprocess.run(["sh", repo / "packaging/install-bundled-plugins.sh",
                        repo / "examples/plugins", staged], check=True)
        return staged

    def check_bundled_plugins(self, version):
        plugins = version / "share/flea/plugins"
        names = {"file-icons", "box", "google-drive", "icloud-drive", "mega", "nextcloud",
                 "onedrive", "pcloud", "proton-drive", "s3-b2"}
        self.assertEqual({path.name for path in plugins.iterdir()}, names)
        for name in sorted(names):
            self.assertTrue((plugins / name / "manifest.json").is_file(), name)
            entry = "plugin.py" if name == "file-icons" else "bin/run"
            program = plugins / name / entry
            self.assertTrue(program.is_file() and os.access(program, os.X_OK), program)
        for path in plugins.rglob("*"):
            self.assertFalse(path.is_symlink(), path)
            self.assertNotEqual(path.name, "__pycache__", path)

    def check_current(self, version):
        self.assertEqual(os.readlink(self.current), f"versions/{version}")
        self.assertEqual(self.launcher.resolve(), self.current.resolve() / "bin/flea")
        self.assertEqual(subprocess.check_output([self.launcher, "--version"], text=True).strip(), version)


def scaled_curl(trace, path, timeouts, add_cleanup):
    real_curl = shutil.which("curl", path=path)
    if real_curl is None:
        raise FileNotFoundError("curl is required for the installer tests")
    real_curl = os.path.abspath(real_curl)
    directory = trace.parent / "curl-wrapper"
    if os.pathsep in str(directory):
        temp_root = tempfile.gettempdir()
        fallback_root = temp_root if os.pathsep not in temp_root else "/tmp"
        fallback = tempfile.TemporaryDirectory(prefix="flea-curl-wrapper.", dir=fallback_root)
        add_cleanup(fallback.cleanup)
        directory = Path(fallback.name)
    else:
        directory.mkdir(exist_ok=True)
    script = directory / "curl_shim.py"
    script.write_text("""import json
import os
import sys

args = sys.argv[1:]
with open(os.environ["FLEA_TEST_CURL_TRACE"], "w", encoding="utf-8") as out:
    json.dump(args, out)
timeouts = json.loads(os.environ["FLEA_TEST_CURL_TIMEOUTS"])
# Sample input: ["--connect-timeout", "15", "--max-time", "300", "--speed-limit", "1024", "--speed-time", "30"]
rewritten = []
index = 0
while index < len(args):
    arg = args[index]
    if arg == "--":
        rewritten.extend(args[index:])
        break
    if arg in timeouts and index + 1 < len(args):
        rewritten.extend([arg, str(timeouts[arg])])
        index += 2
        continue
    rewritten.append(arg)
    index += 1
real_curl = os.environ["FLEA_TEST_REAL_CURL"]
os.execv(real_curl, [real_curl, *rewritten])
""", encoding="ascii")
    wrapper = directory / "curl"
    wrapper.write_text(
        '#!/bin/sh\nexec "$FLEA_TEST_PYTHON" -B "$FLEA_TEST_CURL_SCRIPT" "$@"\n',
        encoding="ascii",
    )
    wrapper.chmod(0o700)
    return {
        "PATH": f"{directory}{os.pathsep}{path}",
        "FLEA_TEST_PYTHON": os.path.abspath(sys.executable),
        "FLEA_TEST_CURL_SCRIPT": str(script),
        "FLEA_TEST_CURL_TRACE": str(trace),
        "FLEA_TEST_REAL_CURL": real_curl,
        "FLEA_TEST_CURL_TIMEOUTS": json.dumps(timeouts),
    }


def release_tls(directory):
    cert = directory / "cert.pem"
    key = directory / "key.pem"
    subprocess.run([
        "openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
        "-subj", "/CN=127.0.0.1", "-addext", "subjectAltName=IP:127.0.0.1",
        "-keyout", key, "-out", cert,
    ], check=True, capture_output=True, timeout=15)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert, key)
    return cert, tls


class ReleaseServer(http.server.ThreadingHTTPServer):
    def __init__(self, tls=None):
        super().__init__(("127.0.0.1", 0), ReleaseHandler)
        if tls is not None:
            self.socket = tls.wrap_socket(self.socket, server_side=True)
        self.assets = {}
        self.accepts = 0
        self.requests = []
        self.stall_path = None
        self.stall_started = threading.Event()
        self.drip_path = None
        self.drip_chunks_sent = 0
        self.stop_transfer = threading.Event()

    def get_request(self):
        connection = super().get_request()
        self.accepts += 1
        return connection

    def release(self, version, *, latest=False, channel=None, tampered=False, **options):
        archive = make_archive(version, **options)
        asset = f"flea-v{version}-linux-{ARCH}.tar.gz"
        digest = hashlib.sha256(archive).hexdigest()
        root = f"/releases/download/v{version}"
        sums = f"{digest}  {asset}\n".encode()
        self.assets[f"{root}/{asset}"] = b"tampered" + archive if tampered else archive
        self.assets[f"{root}/SHASUMS256.txt"] = sums
        if latest:
            self.assets[CHECKSUM_PATH] = sums
        if channel:
            self.assets[f"/releases/download/update-feed/{channel}.json"] = json.dumps({
                "schema_version": 1,
                "channel": channel,
                "version": version,
                "tag_name": f"v{version}",
                "assets": {f"linux-{ARCH}": {"name": asset, "sha256": digest}},
            }).encode()


class ReleaseHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.server.requests.append(self.path)
        if self.path == self.server.stall_path:
            self.server.stall_started.set()
            self.server.stop_transfer.wait()
            return
        if self.path == self.server.drip_path:
            self.drip()
            return
        payload = self.server.assets.get(self.path)
        if payload is None:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def drip(self):
        chunk = bytes(DRIP_CHUNK_BYTES)
        try:
            self.send_response(200)
            self.send_header("Content-Length", str(len(chunk) * DRIP_CHUNKS))
            self.end_headers()
            for _ in range(DRIP_CHUNKS):
                self.wfile.write(chunk)
                self.server.drip_chunks_sent += 1
                if self.server.stop_transfer.wait(DRIP_INTERVAL_SEC):
                    break
        except (BrokenPipeError, ConnectionResetError, ssl.SSLEOFError):
            pass

    def log_message(self, *args):
        pass


class Zeros:
    def read(self, size):
        return bytes(size)


def archive_usage(version):
    with tarfile.open(fileobj=io.BytesIO(make_archive(version)), mode="r:gz") as archive:
        members = archive.getmembers()
        return len(members), sum(member.size for member in members)


def long_name_header(name, target, *, size=None):
    payload = target.encode() + b"\0"
    member = tarfile.TarInfo(name)
    member.type = tarfile.GNUTYPE_LONGNAME
    member.size = len(payload) if size is None else size
    return member, io.BytesIO(payload.ljust(member.size, b"\0"))


def pax_sparse_member(name, format_version):
    member = tarfile.TarInfo(name)
    logical_size = "2"
    member.pax_headers = {
        "0.0": {"GNU.sparse.size": logical_size, "GNU.sparse.numblocks": "1",
                "GNU.sparse.offset": "0", "GNU.sparse.numbytes": "1"},
        "0.1": {"GNU.sparse.size": logical_size, "GNU.sparse.map": "0,1"},
        "1.0": {"GNU.sparse.major": "1", "GNU.sparse.minor": "0", "GNU.sparse.name": name,
                "GNU.sparse.realsize": logical_size},
    }[format_version]
    payload = b"x"
    if format_version == "1.0":
        # The data starts after a tar block containing the extent count, offset and length.
        payload = b"1\n0\n1\n".ljust(tarfile.BLOCKSIZE, b"\0") + payload
    member.size = len(payload)
    return member, io.BytesIO(payload)


def make_archive(version, *, broken=False, extras=(), gui=True, archive_format=tarfile.GNU_FORMAT,
                 desktop=b"[Desktop Entry]\n", plugins=None):
    output = io.BytesIO()
    binary = (
        "#!/bin/sh\n"
        'test "$1" = --version || exit 2\n'
        'if [ -n "${EXPECTED_CURRENT:-}" ]; then\n'
        '    test "$(readlink "$TEST_DATA/current")" = "$EXPECTED_CURRENT" || exit 3\n'
        "fi\n"
        + ("exit 4\n" if broken else f"printf '%s\\n' '{version}'\n")
    ).encode()
    files = {
        "flea": binary,
        "LICENSE": b"license\n",
        "THIRD-PARTY-LICENSES.txt": b"third-party licenses\n",
        "ui/boot/shell.qml": b"Item {}\n",
        "ui/qmldir": b"module Flea\n",
        f"ui/{LONG_NAME}": b"long name\n",
        "i18n/en/flea.json": b"{}\n",
        "shelf/manifest.json": b"{}\n",
        "packaging/com.thisisgm.flea.desktop": desktop,
        "tools/flea-udisks": b"#!/bin/sh\n",
        "tools/flea-gio-auth": b"#!/bin/sh\n",
        "tools/flea-mpris": b"#!/bin/sh\n",
        "tools/flea-filemanager1": b"#!/bin/sh\n",
        "tools/flea-portal": b"#!/bin/sh\n",
    }
    if gui:
        files["flea-gui"] = binary
        files["flea-airdrop"] = binary
        files["flea-airdropd"] = binary
        files["packaging/airdrop/flea-airdropd.service"] = b"[Service]\nExecStart=/usr/lib/flea/flea-airdropd\n"
    root = f"flea-{version}-linux-{ARCH}"
    with tarfile.open(fileobj=output, mode="w:gz", format=archive_format, compresslevel=1) as archive:
        directories = {root}
        for name in files:
            directories.update(str(parent) for parent in (Path(root) / name).parents if parent != Path("."))
        for directory in sorted(directories):
            member = tarfile.TarInfo(directory)
            member.type = tarfile.DIRTYPE
            member.mode = 0o755
            archive.addfile(member)
        for name, content in files.items():
            member = tarfile.TarInfo(f"{root}/{name}")
            member.size = len(content)
            member.mode = 0o755 if content.startswith(b"#!") else 0o644
            archive.addfile(member, io.BytesIO(content))
        if plugins is not None:
            archive.add(plugins, arcname=f"{root}/examples/plugins")
        for member, payload in extras:
            archive.addfile(member, payload)
    return output.getvalue()
