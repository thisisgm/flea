"""Shared startup for the installed and unpacked Flea helpers."""

import importlib
import os
import shutil
import sys


def import_gi():
    retried = os.environ.pop("FLEA_SYSTEM_PYTHON", None) == "1"
    try:
        return importlib.import_module("gi")
    except ImportError:
        system = "/usr/bin/python3"
        in_venv = sys.prefix != sys.base_prefix
        if (retried or not os.access(system, os.X_OK)
                or (not in_venv and os.path.realpath(sys.executable) == os.path.realpath(system))):
            raise
        os.environ["FLEA_SYSTEM_PYTHON"] = "1"
        os.execv(system, [system, *sys.argv])


def resolve_flea_binary(helper):
    chosen = os.environ.get("FLEA_BIN")
    if chosen:
        return chosen
    here = os.path.dirname(os.path.realpath(helper))
    parent, layout = os.path.split(here)
    relatives = ()
    if layout == "tools":
        relatives = ("../flea", "../target/release/flea")
    elif layout == "flea" and os.path.basename(parent) in ("lib", "libexec"):
        relatives = ("../../bin/flea",)
    for relative in relatives:
        candidate = os.path.normpath(os.path.join(here, relative))
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return shutil.which("flea") or "/usr/bin/flea"
