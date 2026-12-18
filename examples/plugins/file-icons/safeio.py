"""Bounded reads of regular files that never block: a FIFO, device or folder in a file's place reads as nothing."""
import os
import stat


def open_regular(path, limit):
    """(descriptor, stat) of a regular file of at most limit bytes; None for a FIFO, device, folder or larger file.

    The open never blocks, and the type is checked on the opened descriptor, not on the name.
    """
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_CLOEXEC)
    except OSError:
        return None
    try:
        info = os.fstat(fd)
    except OSError:
        info = None
    if info is None or not stat.S_ISREG(info.st_mode) or info.st_size > limit:
        os.close(fd)
        return None
    return fd, info


def read_fd(fd, limit):
    """Up to limit + 1 bytes from an open file, so a file that grew past limit shows it."""
    chunks, left = [], limit + 1
    while left > 0:
        chunk = os.read(fd, left)
        if not chunk:
            break
        chunks.append(chunk)
        left -= len(chunk)
    return b"".join(chunks)


def read_text(path, limit):
    """A regular UTF-8 file of at most limit bytes as text; None for anything else, read from the checked descriptor."""
    opened = open_regular(path, limit)
    if opened is None:
        return None
    fd, _ = opened
    try:
        raw = read_fd(fd, limit)
        return raw.decode("utf-8") if len(raw) <= limit else None
    except (OSError, UnicodeDecodeError):
        return None
    finally:
        os.close(fd)
