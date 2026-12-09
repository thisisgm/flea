#!/usr/bin/env python3
"""Headless regression checks for native and legacy benchmark launch paths."""
from contextlib import ExitStack, redirect_stdout
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

REPO = Path(os.environ.get("FLEA_HARNESS_REPO", Path(__file__).resolve().parents[1])).resolve()
TOOLS = REPO / "tools"
sys.path.insert(0, str(TOOLS))
from flea_import import load_source

instant = load_source("flea_field_instant", TOOLS / "flea-field-instant")
nav = instant.N
search = instant.S
strata = load_source("flea_strata_bench", TOOLS / "flea-strata-bench")


def shell_source(name, start, end):
    source = (TOOLS / name).read_text().splitlines(keepends=True)
    first = next(i for i, line in enumerate(source) if line.startswith(start))
    last = next(i for i in range(first + 1, len(source)) if source[i].startswith(end))
    return "".join(source[first:last + 1])


def shell(script, **variables):
    return subprocess.run(["/bin/bash", "-c", "set -eu\n" + script], text=True, capture_output=True,
                          env=dict(os.environ, **variables))


class HarnessTest(unittest.TestCase):
    def setUp(self):
        self.scratch = Path(self.enterContext(tempfile.TemporaryDirectory(prefix="flea-bench-test-")))
        (self.scratch / ".flea-test-sandbox").touch()

    def executable(self, name, script):
        path = self.scratch / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("#!/bin/sh\n" + script + "\n")
        path.chmod(0o755)
        return str(path)

    def test_first_paint_identifies_native_and_explicit_legacy_processes(self):
        gui = self.scratch / "flea-gui"
        shutil.copyfile("/bin/sleep", gui)
        gui.chmod(0o755)
        ui = str(self.scratch / "ui")
        child_code = "import sys; sys.stdin.read()"
        with ExitStack() as stack:
            native = stack.enter_context(subprocess.Popen([str(gui), "30"]))
            stack.callback(native.terminate)
            fallback = stack.enter_context(subprocess.Popen(["flea-gui", "30"], executable="/bin/sleep"))
            stack.callback(fallback.terminate)
            legacy = stack.enter_context(subprocess.Popen(["qs", "-c", child_code, ui + "/boot"],
                                                          executable=sys.executable, stdin=subprocess.PIPE))
            stack.callback(legacy.terminate)
            other = stack.enter_context(subprocess.Popen(["qs", "-c", child_code, ui + "-other/boot"],
                                                         executable=sys.executable, stdin=subprocess.PIPE))
            stack.callback(other.terminate)
            functions = shell_source("flea-first-paint", "is_flea_process() {", "}")
            functions += shell_source("flea-first-paint", "assert_no_flea() {", "}")
            result = shell(functions + """
frontend=gpui
is_flea_process "$native"
is_flea_process "$fallback"
! is_flea_process "$legacy" || exit 1
frontend=qml
is_flea_process "$legacy"
! is_flea_process "$other" || exit 1
pgrep() {
  case "$2" in flea-gui) printf '%s\n' "$native" ;; qs) printf '%s\n' "$other" ;; esac
}
fail() { printf '%s\n' "$*"; exit 7; }
assert_no_flea
""", frontend="gpui", ui=ui, native=str(native.pid), fallback=str(fallback.pid),
                           legacy=str(legacy.pid), other=str(other.pid))
        self.assertEqual((result.returncode, result.stdout), (7, f"Flea is already running as pid {native.pid}\n"),
                         result.stderr)

    def test_first_paint_uses_pid_for_total_and_row(self):
        launcher = self.executable("flea", "printf '%s|%s|%s\\n' \"${FLEA_UI-unset}\" \"${QSG_RHI_BACKEND-unset}\" \"${FLEA_PREWARM-unset}\"")
        functions = shell_source("flea-first-paint", "wait_for_row() {", "}")
        functions += shell_source("flea-first-paint", "run_once() {", "}")
        log = self.scratch / "first-paint.log"
        result = shell(functions + """
fail() { echo "$*" >&2; exit 1; }
stop_shell() { :; }
wait_for_flea_process() { wait "$1"; }
omarchy-drive() {
  if [[ $1 == windows ]]; then printf '%s\\n' '{"class":"com.thisisgm.flea"}'; fi
}
flea_ipc_wait() { [[ $* == "--pid $pid flea total 25 --timeout 1" ]]; }
flea_ipc_drive() {
  [[ $* == "--pid $pid flea rowAt 0" ]] || return 1
  echo row
}
run_once 'native launch' no
""", frontend="gpui", bin=launcher, ui="/legacy/ui", FLEA_UI="/legacy/ui", QSG_RHI_BACKEND="vulkan",
                       FLEA_PREWARM="/legacy/prewarm", prewarm_path=str(self.scratch / "prewarm.json"),
                       dir=str(self.scratch), log=str(log), expected_total="25", expected_row="row", timeout_seconds="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(log.read_text(), "unset|unset|unset\n")

    def test_instant_targets_the_mapped_native_pid(self):
        state = {"activities": [], "errors": 0, "notice": ""}
        for frontend in ("gpui", "qml"):
            with self.subTest(frontend=frontend):
                # A wrapper's PID intentionally differs from the mapped window and from the QML IPC target.
                win = dict(pid=202, address="0x1", at=[0, 0], size=[900, 600], **{"class": "com.thisisgm.flea"})
                ctx = {"keys": object(), "tree": str(self.scratch), "frontend": frontend,
                       "sbx": str(self.scratch), "config_home": "/config"}
                inherited = {"FLEA_UI": "/legacy/ui", "QML_DISK_CACHE_PATH": "/legacy/cache"}
                with patch.multiple(instant, release_all=lambda keys: None, flea_state=lambda *args: "/state"), \
                     patch.multiple(search, ENV=inherited, descendants=lambda pid: {101, 202},
                                    clients=lambda: [win], focus_window=lambda addr: None, park_cursor=lambda: None), \
                     patch.object(instant.Session, "set_region"), patch.object(instant.Session, "outsiders", return_value=[]), \
                     patch.object(instant.time, "sleep"), patch.object(instant.shutil, "which", return_value="/bin/qs"), \
                     patch.object(instant.subprocess, "Popen", return_value=SimpleNamespace(pid=101)) as launch, \
                     patch.object(instant.subprocess, "run", return_value=SimpleNamespace(stdout=json.dumps(state))) as ipc, \
                     patch.object(instant, "qs_pid", return_value=303) as legacy_pid:
                    session = instant.Session(ctx, "/fixture", "list")
                    with session.log:
                        self.assertEqual(instant.activity_state(session), state)
                    env = launch.call_args.kwargs["env"]
                    target = "202" if frontend == "gpui" else "303"
                    self.assertEqual(ipc.call_args.args[0][1:], ["--pid", target, "call", "flea", "statusActivityState"])
                    self.assertEqual(legacy_pid.call_count, int(frontend == "qml"))
                    if frontend == "gpui":
                        self.assertNotIn("FLEA_UI", env)
                        self.assertNotIn("QML_DISK_CACHE_PATH", env)
                        self.assertFalse((self.scratch / "target").exists())
                    else:
                        self.assertEqual(env["FLEA_UI"], str(self.scratch / "ui"))

    def test_preflight_succeeds_without_qs(self):
        bindir = self.scratch / "bin"
        bindir.mkdir()
        for tool in set(search.PREFLIGHT_TOOLS) - {"qs"}:
            self.executable("bin/" + tool, "exit 0")
        runner = self.executable("strata", "printf 'strata 1.0\\n'")
        folio = self.executable("bin/folio", "printf '       folio chooser\n'")
        self.executable("bin/pacman", f'''
case "$1" in
  -Qo) printf '%s is owned by folio 0.8.6-1\n' {folio} ;;
  -Qi) printf 'URL : https://github.com/omacom/folio\n' ;;
  -Q) printf 'folio 0.8.6-1\n' ;;
  *) exit 1 ;;
esac
''')
        protocol_dir = self.scratch / "staging"
        for xml in search.PREFLIGHT_XML:
            path = protocol_dir / (xml + ".xml")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.touch()
        sock = self.scratch / "ydotool"
        sock.touch()
        with patch.dict(os.environ, PATH=str(bindir), WAYLAND_PROTOCOLS=str(self.scratch),
                        STRATA_BIN=runner, FOLIO_BIN=folio, YDOTOOL_SOCKET=str(sock)):
            for tool in (search, nav):
                with self.subTest(tool=tool.__name__), redirect_stdout(io.StringIO()) as out:
                    self.assertEqual(tool.preflight(), 0, out.getvalue())
                    self.assertNotIn(" qs ", out.getvalue())

    def test_only_calibration_requires_qs_for_native_runs(self):
        with patch.dict(os.environ, PATH=str(self.scratch)):
            for tool in (search, nav, instant):
                with self.subTest(tool=tool.__name__), \
                     patch.object(search, "session_env", side_effect=AssertionError("calibration reached session setup")), \
                     self.assertRaisesRegex(SystemExit, r"calibrate requires Quickshell"):
                    tool.main(["calibrate", "--runs", "1"])
            with redirect_stdout(io.StringIO()):
                self.assertEqual(instant.main(["budget"]), 0)

    def test_instant_held_run_records_missing_repeat_calibration(self):
        (self.scratch / "fixtures.json").write_text(json.dumps({"root": str(self.scratch)}))
        with patch.multiple(instant, parts=lambda *a: {"p2-held": []}, repeat_settings=lambda plan: {"rate": 40}), \
             patch.object(instant, "repeat_probe", side_effect=AssertionError("repeat probe reached without qs")), \
             patch.multiple(search, ENV=None, session_env=dict, require_idle=lambda: None, UI_TOKENS=[], GUI_BINARIES=[], \
                            BACKEND_BINARIES=[], build_recorder=lambda path: path, monitor=dict, arm_identity=dict), \
             patch.object(nav, "NavKeys", object), patch.dict(os.environ, PATH=str(self.scratch)), \
             patch.object(instant.subprocess, "run", return_value=SimpleNamespace(stdout="fixture\n", returncode=0)), \
             redirect_stdout(io.StringIO()):
            self.assertEqual(instant.run_part("p2-held", str(self.scratch), str(REPO), str(self.scratch), frontend="gpui"), 0)
        repeat = json.loads((self.scratch / "census-p2-held.jsonl").read_text())["manifest"]["repeat"]
        self.assertIn("Quickshell", repeat["skipped"])
        self.assertNotIn("max_events", repeat)

    def test_search_cache_is_created_only_for_qml(self):
        cache = self.scratch / "qml-cache"
        arm = {"entrant": "flea", "flea_bin": "/product/flea", "flea_dir": "/product"}
        with patch.multiple(search, flea_state=lambda *args: "/state", qml_cache=lambda bin: str(cache),
                            ENV={"FLEA_UI": "/inherited/ui", "QML_DISK_CACHE_PATH": "/inherited/cache"}), \
             patch.object(search.shutil, "which", return_value="/bin/qs"):
            _, extra = search.entrant_argv(dict(arm, frontend="gpui"), "/fixture", {})
            self.assertFalse(cache.exists())
            self.assertNotIn("QML_DISK_CACHE_PATH", search.entrant_environment(extra))
            _, extra = search.entrant_argv(dict(arm, frontend="qml"), "/fixture", {})
            self.assertTrue(cache.is_dir())
            self.assertEqual(search.entrant_environment(extra)["QML_DISK_CACHE_PATH"], str(cache))

    def test_field_bench_anchor_roster_and_theme_follow_selected_frontends(self):
        setup = shell_source("flea-field-bench", "# anchor setup begin", "# anchor setup end")
        build = shell_source("flea-field-bench", "build_entrants() {", "}")
        probe = shell_source("flea-field-bench", "selected_entrants_need_qt_theme() {", "}")
        for version, companion, frontend in (("0.3.12", False, "qml"), ("0.3.12", True, "qml"),
                                              ("0.4.3", True, "gpui")):
            with self.subTest(version=version, companion=companion):
                tree = f"anchor-{version}-{companion}"
                anchor = self.executable(f"{tree}/bin/flea", f"printf '{version}\\n'")
                link = self.scratch / tree / "flea"
                link.symlink_to(anchor)
                if companion:
                    self.executable(f"{tree}/bin/flea-gui", "exit 0")
                result = shell(setup + build + probe + """
build_entrants
printf '%s\n' "$ANCHOR_FRONTEND" "${ENTRANTS[1]}"
only_has() { [[ $1 == "$selected" ]]; }
for selected in flea flea-anchor dolphin pcmanfm; do
  if selected_entrants_need_qt_theme; then printf '%s\n' "$selected"; fi
done
""", ANCHOR_FRONTEND="", ANCHOR_BIN=str(link), ANCHOR_REPO=str(link.parent), HARNESS_DIR=str(TOOLS),
                               FLEA_REPO=str(self.scratch), FLEA_BIN="/candidate/flea", FLEA_FRONTEND="gpui",
                               FIELD_FRONTEND="gpui", FLEA_UI="/candidate/ui", FLEA_QMLCACHE="/cache",
                               FLEA_STATE="/state", ANCHOR_STATE="/anchor-state", FIXTURE="/fixture",
                               TUI_CLASS="flea", TUI_TERM="kitty", TUI_CONF="/tui", STRATA_BIN="/strata",
                               FLEA_RIVAL_MANIFEST="")
                self.assertEqual(result.returncode, 0, result.stderr)
                detected, row, *need_theme = result.stdout.splitlines()
                self.assertEqual(detected, frontend)
                self.assertEqual(row.split("|")[3], "flea-gui" if frontend == "gpui" else "qs")
                if frontend == "gpui":
                    self.assertEqual(row.split("|")[4], str(Path(anchor).with_name("flea-gui")))
                self.assertEqual(need_theme, (["flea-anchor"] if frontend == "qml" else []) + ["dolphin", "pcmanfm"])

    def test_field_bench_invalid_anchor_frontend_names_input_and_choices(self):
        setup = shell_source("flea-field-bench", "# anchor setup begin", "# anchor setup end")
        result = shell(setup, ANCHOR_FRONTEND="GTK", ANCHOR_REPO="", ANCHOR_BIN="", HARNESS_DIR=str(TOOLS))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("invalid ANCHOR_FRONTEND=GTK, want gpui or qml", result.stderr)

    def test_strata_binds_and_launches_both_anchor_frontends(self):
        qml_anchor = self.executable("qml/target/release/flea", "printf '0.3.12\\n'")
        qml_ui = self.scratch / "qml/ui/boot"
        qml_ui.mkdir(parents=True)
        (qml_ui / "shell.qml").write_text("import QtQuick\n")
        gpui_anchor = self.executable("gpui/flea", "printf '0.4.3\\n'")
        gui = self.executable("gpui/flea-gui", "exit 0")

        class LaunchCaptured(Exception):
            pass

        (self.scratch / "trials").mkdir()
        native = SimpleNamespace(ENV={"QML_DISK_CACHE_PATH": "/inherited/cache"})
        for frontend, anchor, ident, version in (("qml", qml_anchor, "flea-0.3.12", "0.3.12"),
                                                 ("gpui", gpui_anchor, "flea-anchor", "0.4.3")):
            with self.subTest(frontend=frontend):
                root = self.scratch / (frontend + "-run")
                root.mkdir()
                (root / strata.MARKER).touch()
                subprocess.run([sys.executable, "-B", str(TOOLS / "flea-strata-bench"), "init", str(root),
                                "--anchor-bin", anchor], check=True, capture_output=True, text=True)
                plan = strata.read_plan(root)
                self.assertEqual(list(plan["entrants"])[1], ident)
                self.assertEqual(plan["entrants"][ident]["frontend"], frontend)
                if frontend == "qml":
                    self.assertEqual(plan["entrants"][ident]["expected_version"], version)
                    self.executable("qml/target/release/flea-gui", "exit 0")
                inventory = strata.inventory(plan)
                checked = strata.bind_products(plan, {"entrants": inventory}, [ident])["identities"][ident]
                self.assertEqual(checked["version"], version)
                self.assertEqual(checked["frontend"], frontend)
                if frontend == "gpui":
                    self.assertEqual(checked["gui_sha256"], hashlib.sha256(Path(gui).read_bytes()).hexdigest())
                else:
                    self.assertNotIn("gui", inventory[ident])
                inventory[ident]["product_identity"] = checked
                group = SimpleNamespace(join=None, close=lambda: None)
                with patch.object(strata, "AppGroup", return_value=group), \
                     patch.object(strata.subprocess, "Popen", side_effect=LaunchCaptured) as launch, \
                     self.assertRaises(LaunchCaptured):
                    strata.run_trial(self.scratch, plan, {"entrant": ident, "id": frontend}, native, inventory)
                env = launch.call_args.kwargs["env"]
                self.assertEqual(env["FLEA_FRONTEND"], frontend)
                self.assertEqual("QML_DISK_CACHE_PATH" in env, frontend == "qml")
                if frontend == "gpui":
                    Path(gui).rename(Path(gui).with_suffix(".withheld"))
                    with self.assertRaisesRegex(ValueError, "flea-anchor flea-gui companion is missing"):
                        strata.bind_products(plan, {"entrants": strata.inventory(plan)}, [ident])
                    incomplete = self.scratch / "incomplete-run"
                    incomplete.mkdir()
                    (incomplete / strata.MARKER).touch()
                    result = subprocess.run([sys.executable, "-B", str(TOOLS / "flea-strata-bench"), "init", str(incomplete),
                                             "--anchor-bin", anchor], capture_output=True, text=True)
                    self.assertEqual(result.returncode, 3, result.stderr)
                    self.assertIn("reports '0.4.3'; the anchor needs QML 0.3.12 or a GPUI sibling flea-gui", result.stderr)
                    self.assertFalse((incomplete / "plan.json").exists())

    def test_manifest_and_gate_reject_invalid_or_missing_gpui_anchor(self):
        anchor = self.executable("anchor/flea", "printf '0.4.3\\n'")
        manifest = self.scratch / "anchor.md"
        commands = ([str(TOOLS / "flea-bench-manifest"), str(manifest), str(self.scratch)],
                    [sys.executable, "-B", str(TOOLS / "flea-bench-gate"), "record-context", str(self.scratch)])
        for requested, message in (("GTK", "invalid ANCHOR_FRONTEND=GTK, want gpui or qml"),
                                   ("gpui", "ANCHOR_FRONTEND=gpui needs an executable sibling flea-gui")):
            for command in commands:
                with self.subTest(requested=requested, command=command):
                    env = dict(os.environ, FLEA_REPO=str(REPO), FIELD_FRONTEND="gpui", FLEA_FRONTEND="gpui",
                               ANCHOR_BIN=anchor, ANCHOR_FRONTEND=requested)
                    result = subprocess.run(command, input="", env=env, capture_output=True, text=True)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(message, result.stderr)
                    self.assertEqual(result.stdout, "")
                    self.assertFalse(manifest.exists())

    def test_gate_records_gpui_anchor_without_boot_qml(self):
        candidate = self.executable("candidate/flea", "printf '0.4.4\\n'")
        self.executable("candidate/flea-gui", "exit 0")
        anchor = self.executable("anchor/flea", "printf '0.4.3\\n'")
        gui = self.executable("anchor/flea-gui", "exit 0")
        env = dict(os.environ, FLEA_REPO=str(REPO), FLEA_BIN=candidate, ANCHOR_BIN=anchor,
                   ANCHOR_REPO=str(self.scratch), ANCHOR_UI=str(self.scratch / "anchor/ui"))
        env.pop("ANCHOR_FRONTEND", None)
        output = subprocess.check_output([sys.executable, "-B", str(TOOLS / "flea-bench-gate"),
                                          "record-context", str(self.scratch)], env=env, text=True)
        builds = json.loads(output)["builds"]
        self.assertEqual(builds["flea-anchor"]["gui"]["path"], gui)
        self.assertNotIn("ui_sha256", builds["flea-anchor"])
        self.assertNotIn("ui_sha256", builds["flea"])

    def test_metrics_gate_routes_an_explicit_pid_without_looking_up_ui(self):
        launcher = self.executable("flea", "printf '%s\\n' \"$@\" >> \"$IPC_LOG\"\nprintf 'baseSize=15\\n'")
        log = self.scratch / "ipc.log"
        env = dict(os.environ, FLEA_BIN=launcher, FLEA_FRONTEND="gpui", FLEA_PID="202",
                   IPC_LOG=str(log), XDG_RUNTIME_DIR=str(self.scratch))
        result = subprocess.run(["/bin/bash", str(TOOLS / "flea-metrics-gate")], env=env, text=True, capture_output=True)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("seam reports [15]", result.stdout)
        self.assertEqual(log.read_text().splitlines(), ["ipc", "--pid", "202", "call", "flea", "tokens"])


if __name__ == "__main__":
    unittest.main()
