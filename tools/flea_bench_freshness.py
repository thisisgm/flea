"""Report peer versions against the local pacman sync databases, offline."""

import argparse
from pathlib import Path
import shutil
import sys
import time

from flea_bench_folio import PROCESS_ERRORS, field, package_owner, run, upstream_url

SECONDS_PER_HOUR = 3600


def report(peers, sync_dir, max_hours, now):
    print("## Peer version freshness\n")
    for repo in ("extra", "omarchy"):
        database = sync_dir / (repo + ".db")
        try:
            age = (now - database.stat().st_mtime) / SECONDS_PER_HOUR
            status = f"{age:.1f} hours old"
            if age < 0 or age > max_hours:
                status += f" (WARNING: outside the {max_hours}-hour freshness window)"
        except OSError:
            status = "unavailable; freshness unproven"
        print(f"- {repo} sync database: {status}")
    if not shutil.which("pacman"):
        print("- pacman is unavailable; packaged peer freshness is unproven")
        return

    for peer, binary in peers:
        if not binary:
            continue
        try:
            owned = package_owner(run(["pacman", "-Qo", "--", str(Path(binary).resolve())]))
            if not owned:
                continue
            name, version = owned
            installed = run(["pacman", "-Q", "--", name])
            if installed.returncode or installed.stdout.strip().split() != [name, version]:
                print(f"- {peer}: package ownership changed or package version unreadable; freshness unproven")
                continue
            target = f"omarchy/{name}" if peer == "folio" else name
            sync = run(["pacman", "-Si", "--", target])
            latest = field(sync.stdout, "Version") if sync.returncode == 0 else ""
            if latest and peer == "folio" and not upstream_url(field(sync.stdout, "URL")):
                latest = ""
                status = "WARNING: unexpected Folio sync package URL; freshness unproven"
            elif latest:
                compare = run(["vercmp", version, latest])
                comparison = int(compare.stdout) if compare.returncode == 0 else None
                status = {-1: "WARNING: installed version is behind", 0: "matches local sync",
                          1: "newer than local sync"}.get(comparison, "version comparison unavailable")
            else:
                status = "sync package unavailable; freshness unproven"
            print(f"- {peer}: installed {name} {version}; {target} sync version {latest or 'unknown'}; {status}")
        except (ValueError, *PROCESS_ERRORS):
            print(f"- {peer}: version comparison unavailable; freshness unproven")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("max_hours", type=int)
    parser.add_argument("--sync-dir", type=Path, default=Path("/var/lib/pacman/sync"))
    args = parser.parse_args()
    peers = []
    for number, line in enumerate(sys.stdin, start=1):
        if not line.strip():
            continue
        # Sample stdin row: folio<TAB>/usr/bin/folio
        peer, delimiter, binary = line.rstrip("\n").partition("\t")
        if not delimiter or not peer.strip():
            sys.exit(f"Flea peer freshness: malformed stdin line {number}, expected peer<TAB>binary")
        peers.append((peer, binary))
    report(peers, args.sync_dir, args.max_hours, time.time())
