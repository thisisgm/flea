#!/usr/bin/env python3
"""An unchanged, late network link must leave all eight Down keys working."""

import os
from pathlib import Path
import re
import select
import subprocess
import sys
import tempfile
import time

import tui_pty


# Only the I/O boundary is simulated. Mount classification, the backend protocol,
# relists, key decoding and cursor movement all use the normal binary.
PRELOAD = r"""
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

int open64(const char *path, int flags, ...) {
    int mode = 0;
    if ((flags & O_CREAT) || (flags & O_TMPFILE) == O_TMPFILE) {
        va_list args;
        va_start(args, flags);
        mode = va_arg(args, int);
        va_end(args);
    }
    const char *fixture = getenv("FLEA_TEST_MOUNTINFO");
    if (fixture && path && strcmp(path, "/proc/self/mountinfo") == 0)
        path = fixture;
    return syscall(SYS_openat, AT_FDCWD, path, flags, mode);
}

int statx(int dir, const char *path, int flags, unsigned int mask, struct statx *out) {
    if (path && !(flags & AT_SYMLINK_NOFOLLOW)) {
        const char *leaf = strrchr(path, '/');
        leaf = leaf ? leaf + 1 : path;
        if (strcmp(leaf, "to-file") == 0)
            usleep(700000);
    }
    return syscall(SYS_statx, dir, path, flags, mask, out);
}
"""

SGR = re.compile(r"\x1b\[[0-9;:]*m")
CURSOR = re.compile(r"\u258e[^\x1b\r\n]{0,12}(r\d\d\.txt)")


def cursor(term):
    painted = SGR.sub("", term.data.decode("utf-8", errors="replace"))
    rows = CURSOR.findall(painted)
    return rows[-1] if rows else None


def pump(term, seconds):
    deadline = time.monotonic() + seconds
    while (remaining := deadline - time.monotonic()) > 0:
        if select.select([term.master], [], [], remaining)[0]:
            term.data += os.read(term.master, tui_pty.READ_BYTES)


def run(binary, root):
    (root / ".flea-test-sandbox").touch()
    _, env = tui_pty.fixture(root)
    work = root / "subject"
    work.mkdir()
    share = root / "share"
    share.mkdir()
    (share / "file").write_text("remote")
    for index in range(15):
        (work / f"r{index:02}.txt").write_text("local")
    (work / "to-file").symlink_to(share / "file")
    source = root / "delay.c"
    library = root / "delay.so"
    source.write_text(PRELOAD)
    subprocess.run(["cc", "-shared", "-fPIC", "-o", library, source], check=True)
    mounts = root / "mountinfo"
    mounts.write_text(f"1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {share} rw - fuse.sshfs test:/ rw\n")
    env["COLORTERM"] = "truecolor"
    env["LD_PRELOAD"] = str(library)
    env["FLEA_TEST_MOUNTINFO"] = str(mounts)
    env["FLEA_I18N"] = str(Path(__file__).resolve().parents[1] / "i18n")
    sibling = root / "sibling"
    sibling.mkdir()
    with tui_pty.Session(binary, root, work, env) as term:
        term.wait(lambda _: cursor(term) == "r00.txt")
        pump(term, 0.35)
        for _ in range(8):
            (sibling / "create").touch()
            (sibling / "create").rename(sibling / "renamed")
            (sibling / "renamed").unlink()
            term.send(b"\x1b[B")
            pump(term, 0.12)
        pump(term, 1.0)
        assert cursor(term) == "r08.txt", f"eight Down keys selected {cursor(term)}"
        term.send(b"q")
        term.finish()
    print("Eight Down keys selected r08.txt.")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="flea-slow-link-") as work:
        run(Path(sys.argv[1]).resolve(), Path(work))
