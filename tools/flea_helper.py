"""Find the launcher from an installed or unpacked Flea helper."""

import os
import shutil


def resolve_flea_binary(helper):
    chosen = os.environ.get("FLEA_BIN")
    if chosen:
        return chosen
    here = os.path.dirname(os.path.realpath(helper))
    for relative in ("../../bin/flea", "../flea", "../target/release/flea"):
        candidate = os.path.normpath(os.path.join(here, relative))
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return shutil.which("flea") or "/usr/bin/flea"
