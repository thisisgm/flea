"""Synthetic Folio executables and package metadata for offline harness tests."""

import importlib.machinery
import importlib.util
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

UPSTREAM = "https://github.com/omacom/folio"
WRONG = "https://github.com/toolstack/folio"


def module(tools, name):
    loader = importlib.machinery.SourceFileLoader(name, str(tools / name))
    spec = importlib.util.spec_from_loader(name, loader)
    result = importlib.util.module_from_spec(spec)
    loader.exec_module(result)
    return result


class Fixture(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="flea-folio-test-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.repo = self.tools.parent
        (self.root / ".flea-test-sandbox").touch()
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.env = dict(os.environ, HOME=str(self.root), PATH=str(self.bin) + ":/usr/bin:/bin",
                        FOLIO_BIN="", FOLIO_SRC="", FOLIO_VIEW="", TEST_FOLIO_URL=UPSTREAM,
                        TEST_PACKAGE_VERSION="0.8.5-1", TEST_SYNC_VERSION="0.8.6-1", TEST_PACKAGED="yes",
                        FLEA_REPO=str(self.repo), ANCHOR_BIN="", FIELD_FRONTEND="", FLEA_FRONTEND="",
                        PYTHONDONTWRITEBYTECODE="1")
        self.folio = self.script(self.bin / "folio", '''case "$1" in
  --help) printf 'usage: folio [PATH|URI]\\n       folio chooser\\n' ;;
  --version) printf 'unexpected version probe\\n' >> "$HOME/folio-executed"; exit 1 ;;
  *) printf '%s\\n' "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$@" ;;
esac
''')
        self.script(self.bin / "pacman", '''case "$1" in
  -Qo) [ "$TEST_PACKAGED" = yes ] && [ "${!#}" = "$HOME/bin/folio" ] || exit 1
       printf '%s is owned by folio %s\\n' "${!#}" "$TEST_PACKAGE_VERSION" ;;
  -Qi) [ "$TEST_PACKAGED" = yes ] || exit 1
       printf 'Name            : folio\\nURL             : %s\\n' "$TEST_FOLIO_URL" ;;
  -Q) [ "${!#}" = folio ] || exit 1
      printf 'folio %s\\n' "$TEST_PACKAGE_VERSION" ;;
  -Si) [ "${!#}" = omarchy/folio ] || exit 1
       printf 'Version         : %s\\nURL             : %s\\n' "$TEST_SYNC_VERSION" "$TEST_FOLIO_URL" ;;
  *) exit 1 ;;
esac
''')
        self.script(self.bin / "vercmp", 'printf -- "-1\\n"\n')

    @staticmethod
    def script(path, text):
        path.write_text("#!/bin/bash\n" + text)
        path.chmod(0o700)
        return path

    def invoke(self, *argv, data="", env=None, rc=0):
        result = subprocess.run([str(a) for a in argv], env=self.env | (env or {}), input=data,
                                capture_output=True, text=True, timeout=25)
        self.assertEqual(result.returncode, rc, (argv, result.stdout, result.stderr))
        return result

    def manifest(self, **changes):
        return self.invoke(self.repo / "tools/flea-bench-manifest", self.root / "run.manifest.md", self.root,
                           data="folio|gui|folio\n", **changes)

    def source(self):
        src = self.root / "checkout"
        (src / "build").mkdir(parents=True)
        (src / "src").mkdir()
        self.invoke("git", "init", "-q", src)
        (src / ".gitignore").write_text("build/\n")
        (src / "CMakeLists.txt").write_text("project(folio)\n")
        (src / "src/main.cpp").write_text("// fixture\n")
        self.invoke("git", "-C", src, "add", ".gitignore", "CMakeLists.txt", "src")
        self.commit(src)
        self.invoke("git", "-C", src, "tag", "v0.8.6")
        binary = self.script(src / "build/folio", "printf '       folio chooser\\n'\n")
        return src, binary

    def commit(self, src, *args, env=None):
        self.invoke("git", "-C", src, "-c", "user.name=GM", "-c", "user.email=gianmarcomorales@icloud.com",
                    "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", "commit", "-qm", "fixture",
                    *args, env=env)

    def shell_function(self, filename, name):
        # Sample function: "run_order() {\n  printf '0 1\\n'\n}"
        source = (self.repo / "tools" / filename).read_text()
        match = re.search(r"^" + re.escape(name) + r"\(\) \{\n.*?^\}$", source, re.M | re.S)
        self.assertIsNotNone(match, name)
        return match[0]
