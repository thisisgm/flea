#!/usr/bin/env python3
"""Example emblems plugin returning semantic status badges for visible viewport paths."""
import json
import os
import sys

MAX_MESSAGE_BYTES = 65536
# Envelope {"op":"emblems","emblems":{}} is 29 bytes; keep a small safety margin.
REPLY_BUDGET_BYTES = MAX_MESSAGE_BYTES - 64


def classify(path):
    name = os.path.basename(path)
    if name.endswith(".conflict"):
        return ["conflict"]
    if name.endswith(".part"):
        return ["syncing"]
    if name.endswith(".lock"):
        return ["locked"]
    if name.endswith(".txt"):
        return ["synced"]
    return None


def encode_emblems(paths):
    emblems = {}
    used = 32
    for path in paths:
        if not isinstance(path, str):
            continue
        badges = classify(path)
        if badges is None:
            continue
        entry_bytes = (
            len(json.dumps(path, ensure_ascii=False).encode("utf-8"))
            + len(json.dumps(badges, ensure_ascii=False, separators=(",", ":")).encode("utf-8"))
            + 2
        )
        if used + entry_bytes > REPLY_BUDGET_BYTES:
            break
        emblems[path] = badges
        used += entry_bytes
    return json.dumps(
        {"op": "emblems", "emblems": emblems},
        ensure_ascii=False,
        separators=(",", ":"),
    )


def main():
    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        msg = json.loads(raw)
        op = msg.get("op")
        if op == "hello":
            print(json.dumps({"op": "ready", "protocolVersion": 1}), flush=True)
        elif op == "settings":
            print(json.dumps({"op": "done"}), flush=True)
        elif op == "emblems":
            print(encode_emblems(msg.get("paths", [])), flush=True)
        elif op == "cancel":
            return


if __name__ == "__main__":
    main()
