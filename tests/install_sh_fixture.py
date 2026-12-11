"""Loopback TLS server and release archive fixtures for install-sh.py."""
import hashlib
import http.server
import io
import json
from pathlib import Path
import platform
import ssl
import subprocess
import tarfile
import threading


ARCH = platform.machine()
LONG_NAME = "x" * 100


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
    def __init__(self, tls):
        super().__init__(("127.0.0.1", 0), ReleaseHandler)
        self.socket = tls.wrap_socket(self.socket, server_side=True)
        self.assets = {}
        self.requests = []
        self.stall_path = None
        self.release_stall = threading.Event()


    def release(self, version, *, latest=False, channel=None, tampered=False, **options):
        archive = make_archive(version, **options)
        asset = f"flea-v{version}-linux-{ARCH}.tar.gz"
        digest = hashlib.sha256(archive).hexdigest()
        root = f"/releases/download/v{version}"
        sums = f"{digest}  {asset}\n".encode()
        self.assets[f"{root}/{asset}"] = b"tampered" + archive if tampered else archive
        self.assets[f"{root}/SHASUMS256.txt"] = sums
        if latest:
            self.assets["/releases/latest/download/SHASUMS256.txt"] = sums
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
            self.server.release_stall.wait()
            return
        payload = self.server.assets.get(self.path)
        if payload is None:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *args):
        pass


def make_archive(version, *, broken=False, extras=(), gui=True):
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
        "packaging/com.thisisgm.flea.desktop": b"[Desktop Entry]\n",
        "tools/flea-udisks": b"#!/bin/sh\n",
        "tools/flea-gio-auth": b"#!/bin/sh\n",
        "tools/flea-mpris": b"#!/bin/sh\n",
        "tools/flea-filemanager1": b"#!/bin/sh\n",
        "tools/flea-portal": b"#!/bin/sh\n",
    }
    if gui:
        files["flea-gui"] = binary
    root = f"flea-{version}-linux-{ARCH}"
    with tarfile.open(fileobj=output, mode="w:gz", format=tarfile.GNU_FORMAT, compresslevel=1) as archive:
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
        for member, payload in extras:
            archive.addfile(member, payload)
    return output.getvalue()
