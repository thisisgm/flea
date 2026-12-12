"""Exercise both D-Bus entry points without a desktop or installed helpers."""

import os
from pathlib import Path
import runpy
import shutil
import sys
import tempfile
import types
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parent.parent / "tools"


def executable(path, mode=0o700):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("#!/bin/sh\nexit 0\n")
    path.chmod(mode)
    return str(path)


class HelperLookup(unittest.TestCase):
    def test_launcher_precedence_for_both_services(self):
        gi = types.ModuleType("gi")
        gi.require_version = lambda *_: None
        repository = types.SimpleNamespace(Gio=None, GLib=None)
        names = ("flea-portal", "flea-filemanager1")
        with tempfile.TemporaryDirectory(prefix="flea-helper-test.") as temp, patch.dict(
            sys.modules, {"gi": gi, "gi.repository": repository}
        ), patch.object(sys, "path", sys.path.copy()):
            root = Path(temp)
            (root / ".flea-test-sandbox").touch()
            helpers = root / "prefix/lib/flea"
            helpers.mkdir(parents=True)
            for name in ("flea_helper.py", "flea_portal_request.py", *names):
                shutil.copyfile(TOOLS / name, helpers / name)
            lookup = [runpy.run_path(str(helpers / name))["flea_binary"] for name in names]
            installed = root / "prefix/bin/flea"
            sibling = root / "unpacked/flea"
            searched = root / "search/flea"
            unpacked = root / "unpacked/tools"
            unpacked.mkdir(parents=True)
            for name in ("flea_helper.py", "flea_portal_request.py", *names):
                shutil.copyfile(TOOLS / name, unpacked / name)
            raw_lookup = [runpy.run_path(str(unpacked / name))["flea_binary"] for name in names]
            dev = root / "unpacked/target/release/flea"
            with patch.dict(os.environ, {"PATH": str(searched.parent), "FLEA_BIN": "/chosen"}):
                for resolve in lookup + raw_lookup:
                    self.assertEqual(resolve(), "/chosen")
                os.environ["FLEA_BIN"] = ""
                self.assertEqual([resolve() for resolve in lookup + raw_lookup], ["/usr/bin/flea"] * 4)
                search_result = executable(searched)
                self.assertEqual([resolve() for resolve in lookup + raw_lookup], [search_result] * 4)
                dev_result = executable(dev)
                self.assertEqual([resolve() for resolve in raw_lookup], [dev_result] * 2)
                path = executable(sibling, 0o600)
                self.assertEqual([resolve() for resolve in raw_lookup], [str(dev)] * 2)
                sibling.chmod(0o700)
                self.assertEqual([resolve() for resolve in raw_lookup], [path] * 2)
                installed_result = executable(installed)
                self.assertEqual([resolve() for resolve in lookup], [installed_result] * 2)


if __name__ == "__main__":
    unittest.main()
