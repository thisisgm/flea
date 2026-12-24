#!/usr/bin/env python3
"""Fail a field bench whose median map time or pre-attach commit count regressed for one entrant."""
import argparse
import csv
import math
from pathlib import Path
import statistics
import sys


def milliseconds(text):
    value = float(text)
    if not math.isfinite(value) or value <= 0:
        raise argparse.ArgumentTypeError(f"{text} is not a positive number of milliseconds")
    return value


def number(text):
    try:
        value = float(text)
    except (TypeError, ValueError):
        return None
    return value if math.isfinite(value) and value >= 0 else None


def clean_rows(path, entrant):
    """The rows of one entrant the write guard accepted, with the CSV's columns."""
    with path.open(newline="", encoding="utf-8") as stream:
        reader = csv.DictReader(stream)
        rows = [row for row in reader if row.get("id") == entrant and row.get("write_clean") == "1"]
        return rows, reader.fieldnames or []


def mapped_failure(rows, limit):
    """Print the median against the limit and return the failure, or None."""
    values = [number(row.get("mapped_ms")) for row in rows]
    if None in values:
        runs = ", ".join(row.get("run", "?") for row, value in zip(rows, values) if value is None)
        return f"no mapped_ms in run {runs}"
    median = statistics.median(values)
    print(f"mapped_ms: median {median:g} ms over {len(values)} runs "
          f"({min(values):g} to {max(values):g}), limit {limit:g} ms")
    return None if median <= limit else f"median mapped_ms {median:g} is over the {limit:g} ms limit"


def commit_failure(rows, columns):
    """Every run must commit once before its first buffer; fail closed if the CSV did not measure it."""
    if "pre_attach_commits" not in columns:
        return "pre_attach_commits was required but this CSV does not measure it"
    wrong = [f"run {row.get('run')}: {row.get('pre_attach_commits') or 'empty'}"
             for row in rows if number(row.get("pre_attach_commits")) != 1]
    if wrong:
        return f"pre_attach_commits is not 1 ({'; '.join(wrong)})"
    print(f"pre_attach_commits: 1 in all {len(rows)} runs")
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--max-mapped-ms", type=milliseconds)
    parser.add_argument("--require-single-commit", action="store_true")
    parser.add_argument("--entrant", default="flea")
    parser.add_argument("--check-options", action="store_true", help="validate the options and read nothing")
    parser.add_argument("results", nargs="?", type=Path)
    args = parser.parse_args()
    if args.check_options:
        return 0
    if args.results is None:
        parser.error("a results CSV is required")
    try:
        rows, columns = clean_rows(args.results, args.entrant)
    except OSError as error:
        print(f"PERF GATE FAIL: {args.results}: {error.strerror or error}", file=sys.stderr)
        return 1
    except (UnicodeDecodeError, csv.Error) as error:
        print(f"PERF GATE FAIL: {args.results}: {error}", file=sys.stderr)
        return 1
    if not rows:
        print(f"PERF GATE FAIL: {args.results} has no write-clean row for {args.entrant}", file=sys.stderr)
        return 1
    failures = []
    if args.max_mapped_ms is not None:
        failures.append(mapped_failure(rows, args.max_mapped_ms))
    if args.require_single_commit:
        failures.append(commit_failure(rows, columns))
    failures = [failure for failure in failures if failure]
    sys.stdout.flush()
    for failure in failures:
        print(f"PERF GATE FAIL: {args.entrant}: {failure}", file=sys.stderr)
    if failures:
        return 1
    print(f"PERF GATE PASS: {args.entrant}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
