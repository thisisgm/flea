"""Exercise both D-Bus entry points without a desktop or installed helpers."""

import os
from pathlib import Path
import runpy
import shutil
import subprocess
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
            lookup = []
            for layout in ("lib", "libexec"):
                helpers = root / "prefix" / layout / "flea"
                helpers.mkdir(parents=True)
                for name in ("flea_helper.py", "flea_portal_request.py", *names):
                    shutil.copyfile(TOOLS / name, helpers / name)
                lookup.extend(runpy.run_path(str(helpers / name))["flea_binary"] for name in names)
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
                self.assertEqual([resolve() for resolve in lookup + raw_lookup], ["/usr/bin/flea"] * 6)
                search_result = executable(searched)
                self.assertEqual([resolve() for resolve in lookup + raw_lookup], [search_result] * 6)
                dev_result = executable(dev)
                self.assertEqual([resolve() for resolve in raw_lookup], [dev_result] * 2)
                path = executable(sibling, 0o600)
                self.assertEqual([resolve() for resolve in raw_lookup], [str(dev)] * 2)
                executable(root / "bin/flea")
                sibling.chmod(0o700)
                self.assertEqual([resolve() for resolve in raw_lookup], [path] * 2)
                installed_result = executable(installed)
                self.assertEqual([resolve() for resolve in lookup], [installed_result] * 4)

    @unittest.skipUnless(os.access("/usr/bin/python3", os.X_OK), "requires a system Python")
    def test_helpers_retry_with_system_python_when_path_python_lacks_gi(self):
        with tempfile.TemporaryDirectory(prefix="flea-python-test.") as temp:
            root = Path(temp)
            (root / ".flea-test-sandbox").touch()
            python = Path(executable(root / "venv/bin/python3"))
            python.write_text('#!/bin/sh\nexec "$FLEA_TEST_PYTHON" -I -B "$@"\n')
            # Only the system retry loads this stand-in for the distro's PyGObject.
            (root / "gi.py").write_text(
                "import os, subprocess, sys\n"
                "def require_version(*_):\n"
                "    assert 'FLEA_SYSTEM_PYTHON' not in os.environ\n"
                "    print(sys.executable, flush=True)\n"
                "    if sys.argv[0].endswith('flea-filemanager1'):\n"
                "        child = os.path.join(os.path.dirname(sys.argv[0]), 'flea-udisks')\n"
                "        subprocess.run([child], check=True)\n"
                "    os._exit(0)\n"
            )
            subprocess.run(
                ["/usr/bin/python3", "-I", "-B", "-m", "venv", "--without-pip", root / "python"],
                check=True,
            )
            env = {
                **os.environ,
                "PATH": str(python.parent),
                "PYTHONPATH": str(root),
                "PYTHONDONTWRITEBYTECODE": "1",
                "FLEA_TEST_PYTHON": str(root / "python/bin/python3"),
            }
            env.pop("FLEA_SYSTEM_PYTHON", None)
            for name in ("flea-portal", "flea-filemanager1", "flea-udisks", "flea-mpris"):
                with self.subTest(name=name):
                    run = subprocess.run(
                        [TOOLS / name], env=env,
                        capture_output=True, text=True, timeout=10,
                    )
                    self.assertEqual(run.returncode, 0, run.stderr)
                    expected = ["/usr/bin/python3"]
                    if name == "flea-filemanager1":
                        expected.append("/usr/bin/python3")
                    self.assertEqual(run.stdout.splitlines(), expected)
            env["FLEA_SYSTEM_PYTHON"] = "1"
            guarded = subprocess.run(
                [TOOLS / "flea-udisks"], env=env, capture_output=True, text=True, timeout=10,
            )
            self.assertNotEqual(guarded.returncode, 0)
            self.assertIn("No module named 'gi'", guarded.stderr)


if __name__ == "__main__":
    unittest.main()
