"""Folio executable provenance and private benchmark state."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

UPSTREAM = "https://github.com/omacom/folio"
COLLISION = "expected omacom/folio, the Omarchy file manager"
VIEWS = ("columns", "list", "grid")
PROBE_TIMEOUT_SECONDS = 10
PROCESS_ERRORS = (OSError, subprocess.SubprocessError)


def run(argv):
    return subprocess.run(argv, capture_output=True, text=True, timeout=PROBE_TIMEOUT_SECONDS,
                          env=dict(os.environ, LC_ALL="C.UTF-8", LANGUAGE=""))


def field(output, name):
    # Sample pacman -Qi field: URL            : https://github.com/omacom/folio
    match = re.search(rf"^{name}[ \t]*:[ \t]*([^\n]+)$", output, re.M)
    return match[1].strip() if match else ""


def upstream_url(url):
    return isinstance(url, str) and url.rstrip("/").removesuffix(".git") == UPSTREAM


def package_owner(result):
    # Sample pacman -Qo output: /usr/bin/folio is owned by folio 0.8.6-1
    match = re.fullmatch(r".+ is owned by (\S+) (\S+)", result.stdout.strip())
    return match.groups() if result.returncode == 0 and match else None


def package_url(result):
    return field(result.stdout, "URL") if result.returncode == 0 else ""


def resolve(binary=None, source=None):
    source = source or os.environ.get("FOLIO_SRC")
    binary = binary or os.environ.get("FOLIO_BIN") or (str(Path(source) / "build/folio") if source else "")
    if binary:
        path = shutil.which(binary)
        if not path:
            raise ValueError(f"Folio binary is missing or not executable: {binary}")
        return str(Path(path).resolve())
    path = shutil.which("folio")
    if path:
        return str(Path(path).resolve())
    # The conflicting package takes the same package name but ships com.toolstack.Folio only.
    if shutil.which("pacman"):
        url = package_url(run(["pacman", "-Qi", "--", "folio"]))
        if url and not upstream_url(url):
            raise ValueError(f"{COLLISION}; installed package URL is {url}")
    return None


def identity(binary, source=None, query=run):
    binary = Path(binary).resolve(strict=True)
    if binary.name == "com.toolstack.Folio":
        raise ValueError(f"{COLLISION}; found {binary.name}")
    owned = None
    try:
        ownership = query(["pacman", "-Qo", "--", str(binary)])
        owned = package_owner(ownership)
        if ownership.returncode == 0 and not owned:
            raise ValueError(f"cannot read Folio package owner: {ownership.stdout.strip()}")
    except FileNotFoundError:
        pass
    if owned:
        name, version = owned
        url = package_url(query(["pacman", "-Qi", "--", name]))
        if not upstream_url(url):
            raise ValueError(f"{COLLISION}; {name} {version} package URL is {url or 'unavailable'}")
        installed = query(["pacman", "-Q", "--", name])
        if installed.returncode or installed.stdout.strip().split() != [name, version]:
            raise ValueError(f"Folio package version changed during provenance check: {name}")
    help_result = query([str(binary), "--help"])
    # Sample help line: "       folio chooser"
    if help_result.returncode or not any(line.strip() == "folio chooser" for line in
                                         (help_result.stdout + help_result.stderr).splitlines()):
        raise ValueError(f"{COLLISION}; {binary} does not advertise the Folio chooser")
    with binary.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if owned:
        return dict(version=f"{name} {version}", version_source="pacman", sha256=digest,
                    package_name=name, package_version=version, package_url=url)

    source = source or os.environ.get("FOLIO_SRC")
    if not source and binary.parent.name == "build":
        source = binary.parent.parent
    if not source:
        raise ValueError(f"unpackaged Folio binary {binary} needs FOLIO_SRC")

    def git(*args):
        result = query(["git", "-C", str(source), *args])
        if result.returncode:
            raise ValueError(f"cannot verify Folio source {source}: {result.stderr.strip()}")
        return result.stdout.strip()

    root = Path(git("rev-parse", "--show-toplevel"))
    if root != Path(source).resolve() or not binary.is_relative_to(root):
        raise ValueError(f"Folio binary {binary} is outside the FOLIO_SRC checkout {source}")
    commit = git("rev-parse", "HEAD")
    # Sample git log fields: 1780000000 2026-05-28
    committed_at, committed = git("log", "-1", "--format=%ct %cs", commit).split()
    built_at = binary.stat().st_mtime
    if built_at < int(committed_at):
        raise ValueError(f"stale Folio binary {binary} is older than HEAD {commit}; rebuild it")
    # Sample git ls-files -z output: CMakeLists.txt\0src/main.cpp\0
    for entry in git("ls-files", "-z", "--", "CMakeLists.txt", "src").split("\0"):
        tracked = root / entry
        if entry and not tracked.exists():
            raise ValueError(f"stale Folio binary {binary}: tracked input {tracked} is missing; rebuild it")
        if entry and built_at < tracked.stat().st_mtime:
            raise ValueError(f"stale Folio binary {binary} is older than tracked input {tracked}; rebuild it")
    version = git("describe", "--tags", "--always", commit)
    dirty = bool(git("status", "--porcelain"))
    if git("rev-parse", "HEAD") != commit:
        raise ValueError(f"Folio source HEAD changed during provenance check: {root}")
    return dict(version=version, version_source="git", sha256=digest, folio_src=str(root), commit=commit,
                committed=committed, dirty=dirty)


def config(root, view):
    if view not in VIEWS:
        raise ValueError(f"invalid Folio view {view!r}; expected one of {', '.join(VIEWS)}")
    config_path = Path(root) / "folio/folio.conf"
    config_path.parent.mkdir(parents=True, exist_ok=True)
    config_path.write_text(f"[General]\nviewMode={view}\nzoom=1\n", encoding="ascii")


def private_cache(root, thumbnails=None):
    """Keep sharp previews private, with an optional link for shared thumbnail accounting."""
    root = Path(root)
    root.mkdir(parents=True)
    if thumbnails:
        # Allow a parked cache directory that drop_thumbs recreates before each trial.
        (root / "thumbnails").symlink_to(Path(thumbnails).resolve(strict=False), target_is_directory=True)


def manifest_row(binary, kind):
    info = identity(binary)
    if info["version_source"] == "pacman":
        detail = info["version"]
    else:
        state = "DIRTY" if info["dirty"] else "clean"
        detail = (f"source {info['version']} committed {info['committed']} ({state}), "
                  f"built locally from this checkout; commit {info['commit']}; sha256 {info['sha256']}")
    print(f"{'folio':10} {kind:4} {detail}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("binary").add_argument("--verify", action="store_true")
    prepare = commands.add_parser("prepare")
    prepare.add_argument("config")
    prepare.add_argument("view", choices=VIEWS)
    prepare.add_argument("cache")
    prepare.add_argument("thumbnails", nargs="?")
    listing = commands.add_parser("row")
    listing.add_argument("binary")
    listing.add_argument("kind")
    args = parser.parse_args()
    if args.command == "binary":
        binary = resolve()
        if binary:
            if args.verify:
                identity(binary)
            print(binary)
    elif args.command == "prepare":
        config(args.config, args.view)
        private_cache(args.cache, args.thumbnails)
    else:
        manifest_row(args.binary, args.kind)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, *PROCESS_ERRORS) as error:
        sys.exit(f"Folio: {error}")
