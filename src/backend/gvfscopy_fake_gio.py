#!/usr/bin/env python3
import os, sys, time
from pathlib import Path

cmd = sys.argv[1]
args = sys.argv[sys.argv.index("--") + 1:]
log = Path(os.environ["FAKE_GIO_LOG"])
with log.open("ab") as f:
    f.write(cmd.encode() + b"\t" + os.fsencode(args[0]) + (b"\t" + os.fsencode(os.path.realpath(args[1])) if len(args) > 1 else b"") + b"\n")

mode = os.environ.get("FAKE_GIO_MODE", "ok")
if cmd == "cat":
    src = Path(args[0])
    data = src.read_bytes()
    if mode == "fail_enospc":
        sys.stdout.buffer.write(b"partial")
        sys.stderr.write(f"gio: file://{src}: Error writing to file: No space left on device\n")
        sys.exit(1)
    if mode == "error_with_sibling":
        dst, = Path.cwd().rglob(".flea-part-*/part")
        dst.with_name("foreign").write_bytes(b"theirs")
        sys.stderr.write(f"gio: file://{src}: Connection reset by peer\n")
        sys.exit(1)
    if mode == "short":
        sys.stdout.buffer.write(b"tiny")
        sys.exit(0)
    if mode == "cancel":
        sys.stdout.buffer.write(b"half")
        sys.stdout.buffer.flush()
        Path(os.environ["FAKE_GIO_READY"]).touch()
        time.sleep(30)
        sys.exit(0)
    if mode == "appear":
        Path(os.environ["FAKE_GIO_APPEAR"]).write_bytes(b"existing-winner")
    if mode == "mutate_src":
        Path(os.environ["FAKE_GIO_MUTATE"]).write_bytes(b"mutated-during-read" * 10)
    if mode in ("occupied_part", "error_part", "cancel_part", "swapped_short", "swapped_equal", "swapped_cancel"):
        dst, = Path.cwd().rglob(".flea-part-*/part")
        if mode.startswith("swapped_"):
            sys.stdout.buffer.write(data)
            sys.stdout.buffer.flush()
            for _ in range(1000):
                if dst.stat().st_size == len(data):
                    break
                time.sleep(.005)
            else:
                raise AssertionError("stage did not receive stdout")
        dst.rename(dst.with_name("original"))
        dst.write_bytes(b"x" * len(data) if mode == "swapped_equal" else b"theirs")
        dst.chmod(0o600)
        os.utime(dst, (946684800, 946684800))
        Path(os.environ["FAKE_GIO_READY"]).write_bytes(os.fsencode(dst))
        if mode == "error_part":
            sys.stderr.write(f"gio: file://{src}: Connection reset by peer\n")
            sys.exit(1)
        if mode in ("cancel_part", "swapped_cancel"):
            time.sleep(30)
        sys.exit(0)
    half = len(data) // 2
    sys.stdout.buffer.write(data[:half])
    sys.stdout.buffer.flush()
    sys.stdout.buffer.write(data[half:])
elif cmd == "copy":
    src, dst = os.fsencode(args[0]), os.fsencode(args[1])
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
