#!/usr/bin/env python3
"""Field B shared thumbnail cache inspection and Folio readiness checks."""

import argparse
import json
import os
from pathlib import Path
import sys

PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
PNG_IEND = b"IEND"


class CacheCheckError(RuntimeError):
    """Raised when Field B cache or peer readiness preconditions fail."""


def is_complete_png(path):
    """Verify a thumbnail file starts with PNG signature and ends with an IEND chunk."""
    try:
        with Path(path).open("rb") as stream:
            if stream.read(8) != PNG_MAGIC:
                return False
            stream.seek(0, os.SEEK_END)
            if stream.tell() < 20:
                return False
            stream.seek(-12, os.SEEK_END)
            return stream.read(12)[4:8] == PNG_IEND
    except OSError:
        return False


def load_key_map(path):
    """Load flea-bench-keys fixture.map lines ('<md5> <ext>') into a dict."""
    mapping = {}
    for line in Path(path).read_text(encoding="ascii").splitlines():
        parts = line.split()
        if len(parts) == 2:
            mapping[parts[0]] = parts[1]
    return mapping


def inspect_thumbnail_cache(thumbs_dir, key_map=None, verify_png=False):
    """Inspect a shared freedesktop thumbnail cache for Strata 1.3.1, Folio, and peers."""
    root = Path(thumbs_dir)
    by_dir = {}
    keys = set()
    fail_keys = set()
    thumbs_n = 0
    ignored_non_png = 0

    if root.is_dir():
        for entry in sorted(root.iterdir()):
            if not entry.is_dir() or entry.is_symlink():
                continue
            name = entry.name
            dir_count = 0
            for item in entry.rglob("*"):
                if item.is_symlink() or not item.is_file():
                    continue
                if not item.name.endswith(".png"):
                    ignored_non_png += 1
                    continue
                if verify_png and not is_complete_png(item):
                    ignored_non_png += 1
                    continue
                dir_count += 1
                stem = item.name[:-4]
                if name == "fail":
                    fail_keys.add(stem)
                else:
                    keys.add(stem)
            by_dir[name] = dir_count
            if name != "fail":
                thumbs_n += dir_count

    by_format = {}
    fail_by_format = {}
    known_total = 0
    if key_map is not None:
        exts = sorted(set(key_map.values()))
        by_format = {ext: 0 for ext in exts}
        by_format["unknown"] = 0
        fail_by_format = {ext: 0 for ext in exts}
        fail_by_format["unknown"] = 0
        for stem in sorted(keys):
            ext = key_map.get(stem, "unknown")
            by_format[ext] = by_format.get(ext, 0) + 1
            if ext != "unknown":
                known_total += 1
        for stem in sorted(fail_keys):
            ext = key_map.get(stem, "unknown")
            fail_by_format[ext] = fail_by_format.get(ext, 0) + 1

    by_dir_text = ";".join(f"{k}={by_dir[k]}" for k in sorted(by_dir)) if by_dir else "none"
    return {
        "thumbs_n": thumbs_n,
        "unique_keys": len(keys),
        "fail_n": len(fail_keys),
        "ignored_non_png": ignored_non_png,
        "by_dir": by_dir,
        "by_dir_text": by_dir_text,
        "by_format": by_format,
        "fail_by_format": fail_by_format,
        "known_format_total": known_total,
    }


def verify_folio_field_b_ready(config_dir, cache_dir, thumbs_dir, expected_view="grid"):
    """Verify Folio Field B isolated config, cold sharp cache, and thumbnail link."""
    conf_path = Path(config_dir) / "folio" / "folio.conf"
    if not conf_path.is_file():
        raise CacheCheckError(f"Folio config missing: {conf_path}")
    conf_text = conf_path.read_text(encoding="ascii")
    want_line = f"viewMode={expected_view}"
    if want_line not in conf_text.splitlines():
        raise CacheCheckError(f"Folio config {conf_path} lacks {want_line!r}")

    link_path = Path(cache_dir) / "thumbnails"
    if not link_path.is_symlink():
        raise CacheCheckError(f"Folio thumbnail symlink missing: {link_path}")
    expected_target = Path(thumbs_dir).resolve(strict=False)
    actual_target = link_path.readlink()
    if actual_target != expected_target:
        raise CacheCheckError(
            f"Folio thumbnail symlink {link_path} targets {actual_target}, expected {expected_target}"
        )

    sharp_path = Path(cache_dir) / "folio" / "sharp"
    if sharp_path.exists():
        raise CacheCheckError(f"Folio sharp cache is not cold: {sharp_path}")

    return {
        "config": str(conf_path),
        "view": expected_view,
        "thumbnails_target": str(actual_target),
        "sharp_cold": True,
    }


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    cache_cmd = sub.add_parser("cache")
    cache_cmd.add_argument("thumbs_dir")
    cache_cmd.add_argument("--key-map")
    cache_cmd.add_argument("--verify-png", action="store_true")

    folio_cmd = sub.add_parser("folio-check")
    folio_cmd.add_argument("config_dir")
    folio_cmd.add_argument("cache_dir")
    folio_cmd.add_argument("thumbs_dir")
    folio_cmd.add_argument("--view", default="grid")

    args = parser.parse_args(argv)
    if args.command == "cache":
        key_map = load_key_map(args.key_map) if args.key_map else None
        data = inspect_thumbnail_cache(args.thumbs_dir, key_map=key_map, verify_png=args.verify_png)
        print(json.dumps(data, sort_keys=True))
        return 0
    data = verify_folio_field_b_ready(args.config_dir, args.cache_dir, args.thumbs_dir, expected_view=args.view)
    print(json.dumps(data, sort_keys=True))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (CacheCheckError, OSError, ValueError) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        sys.exit(1)
