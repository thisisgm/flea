#!/usr/bin/env python3
import os, sys, time
from pathlib import Path

cmd = sys.argv[1]
args = sys.argv[sys.argv.index("--") + 1:]
log = Path(os.environ["FAKE_GIO_LOG"])
with log.open("ab") as f:
    f.write(cmd.encode() + b"\t" + os.fsencode(args[0]) + (b"\t" + os.fsencode(os.path.realpath(args[1])) if len(args) > 1 else b"") + b"\n")

mode = os.environ.get("FAKE_GIO_MODE", "ok")
if cmd == "copy":
    src, dst = os.fsencode(args[0]), os.fsencode(args[1])
    if mode in ("swapped_short", "swapped_equal", "swapped_cancel"):
        data = open(src, "rb").read()
        with open(dst, "wb") as out:
            out.write(data)
        os.rename(dst, dst + b".original")
        with open(dst, "wb") as out:
            out.write(b"x" * len(data) if mode == "swapped_equal" else b"theirs")
        os.chmod(dst, 0o600)
        os.utime(dst, (946684800, 946684800))
        Path(os.environ["FAKE_GIO_READY"]).write_bytes(os.path.realpath(dst))
        if mode == "swapped_cancel":
            # Unterminated progress is delivered after the child exits.
            sys.stdout.write("Transferred 8 bytes out of 11 bytes (8 bytes/s)")
        sys.exit(0)
    if mode in ("occupied_part", "error_part", "cancel_part"):
        with open(dst, "wb") as out:
            out.write(b"theirs")
        Path(os.environ["FAKE_GIO_READY"]).write_bytes(os.path.realpath(dst))
        if mode == "occupied_part":
            print("overwrite?")
            sys.exit(0)
        elif mode == "error_part":
            sys.stderr.write(f"gio: file://{args[1]}: Connection reset by peer\n")
        else:
            time.sleep(30)
        sys.exit(1)
    if mode == "fail_enospc":
        with open(dst, "wb") as out:
            out.write(b"partial")
        sys.stderr.write(f"gio: file://{args[0]}: Error writing to file: No space left on device\n")
        sys.exit(1)
    if mode == "short":
        with open(dst, "wb") as out:
            out.write(b"tiny")
        sys.exit(0)
    if mode == "cancel":
        with open(dst, "wb") as out:
            out.write(b"half")
        Path(os.environ["FAKE_GIO_READY"]).write_bytes(b"1")
        time.sleep(30)
        sys.exit(0)
    if mode == "appear":
        appear = os.fsencode(os.environ["FAKE_GIO_APPEAR"])
        with open(appear, "wb") as out:
            out.write(b"existing-winner")
    if mode == "mutate_src":
        m = os.fsencode(os.environ["FAKE_GIO_MUTATE"])
        with open(m, "wb") as out:
            out.write(b"mutated-during-read" * 10)
    data = open(src, "rb").read()
    if "-p" in sys.argv or "--progress" in sys.argv:
        half = len(data) // 2
        sys.stdout.write(f"\r\x1b[KTransferred {half}?bytes out of {len(data)}?bytes ({half}?bytes/s)")
        sys.stdout.flush()
    if os.path.lexists(dst) and ("-i" in sys.argv or "--interactive" in sys.argv):
        sys.stdout.write(f"copy: overwrite {args[1]}? ")
        sys.stdout.flush()
        sys.exit(0)
    with open(dst, "wb") as out:
        out.write(data)
    st = os.stat(src)
    os.chmod(dst, st.st_mode & 0o777)
    os.utime(dst, (st.st_atime, st.st_mtime))
    if "-p" in sys.argv or "--progress" in sys.argv:
        sys.stdout.write(f"\r\x1b[KTransferred {len(data)}?bytes out of {len(data)}?bytes ({len(data)}?bytes/s)\n")
        sys.stdout.flush()
elif cmd == "move":
    src, dst = os.fsencode(args[0]), os.fsencode(args[1])
    if os.path.lexists(dst):
        sys.stdout.write(f"move: overwrite {args[1]}? ")
        sys.stdout.flush()
        sys.exit(0)
    os.rename(src, dst)
elif cmd == "remove":
    p = os.fsencode(args[0])
    if os.path.lexists(p):
        os.unlink(p)
