"""Verify the CI distro smoke matrix planner and image fallback pull loop."""
import json
import os
import pathlib
import stat
import subprocess
import tempfile
import textwrap
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
CI_YML = ROOT / ".github" / "workflows" / "ci.yml"


def extract_run_block(workflow_text, anchor):
    """Extract the dedented YAML block scalar for the `run: |` step following anchor."""
    lines = workflow_text.splitlines()
    start = None
    for idx, line in enumerate(lines):
        if anchor in line:
            start = idx
            break
    if start is None:
        raise AssertionError(f"missing anchor {anchor!r} in {CI_YML}")
    run_idx = None
    for idx in range(start, len(lines)):
        if lines[idx].strip() == "run: |":
            run_idx = idx
            break
    if run_idx is None:
        raise AssertionError(f"missing run block after {anchor!r} in {CI_YML}")
    body = []
    block_indent = None
    for line in lines[run_idx + 1 :]:
        if not line.strip():
            body.append("")
            continue
        indent = len(line) - len(line.lstrip(" "))
        if block_indent is None:
            block_indent = indent
        if indent < block_indent:
            break
        body.append(line[block_indent:])
    return "\n".join(body).rstrip() + "\n"


def write_executable(path, content):
    path.write_text(content, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


class CiDistroSmokeTests(unittest.TestCase):
    def setUp(self):
        self.workflow_text = CI_YML.read_text(encoding="utf-8")

    def run_plan(self, event_name):
        script = extract_run_block(self.workflow_text, "name: Plan distro smoke matrix")
        with tempfile.TemporaryDirectory() as tmp:
            output_file = pathlib.Path(tmp) / "github_output"
            output_file.touch()
            env = {
                "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
                "EVENT_NAME": event_name,
                "GITHUB_OUTPUT": str(output_file),
            }
            proc = subprocess.run(
                ["bash", "-euo", "pipefail", "-c", script],
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stderr)
            lines = output_file.read_text(encoding="utf-8").splitlines()
            matrix_lines = [line for line in lines if line.startswith("matrix=")]
            self.assertEqual(len(matrix_lines), 1, lines)
            return json.loads(matrix_lines[0].split("=", 1)[1])["include"]

    def run_smoke_step(self, image, fallback_image, pull_codes, run_code=0):
        script = extract_run_block(
            self.workflow_text, "name: Verify standalone binaries start without Omarchy"
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            bindir = root / "bin"
            bindir.mkdir()
            (root / "dist").mkdir()
            (root / "dist" / "flea-v0.0.0-linux-x86_64.tar.gz").write_bytes(b"")
            log_file = root / "events.log"
            count_file = root / "pull_count"
            count_file.write_text("0\n", encoding="utf-8")

            codes_str = " ".join(str(c) for c in pull_codes)
            write_executable(
                bindir / "docker",
                textwrap.dedent(
                    f"""\
                    #!/usr/bin/env bash
                    set -euo pipefail
                    cmd="$1"
                    shift
                    if [ "$cmd" = "pull" ]; then
                      n=$(cat "{count_file}")
                      echo "$((n + 1))" > "{count_file}"
                      echo "pull $1" >> "{log_file}"
                      codes=({codes_str})
                      if [ "$n" -lt "${{#codes[@]}}" ]; then
                        exit "${{codes[$n]}}"
                      fi
                      exit 0
                    elif [ "$cmd" = "run" ]; then
                      # Image argument sits right before `sh`.
                      img=""
                      prev=""
                      for arg in "$@"; do
                        if [ "$arg" = "sh" ]; then
                          img="$prev"
                          break
                        fi
                        prev="$arg"
                      done
                      echo "run $img" >> "{log_file}"
                      exit {run_code}
                    fi
                    echo "unexpected docker subcommand: $cmd" >&2
                    exit 99
                    """
                ),
            )
            write_executable(
                bindir / "sleep",
                f'#!/usr/bin/env bash\necho "sleep $1" >> "{log_file}"\n',
            )
            write_executable(
                bindir / "tar",
                f'#!/usr/bin/env bash\necho "tar $*" >> "{log_file}"\n',
            )
            env = {
                "PATH": f"{bindir}:{os.environ.get('PATH', '/usr/bin:/bin')}",
                "IMAGE": image,
                "FALLBACK_IMAGE": fallback_image,
                "MANAGER": "apt",
            }
            proc = subprocess.run(
                ["bash", "-euo", "pipefail", "-c", script],
                cwd=root,
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            events = (
                log_file.read_text(encoding="utf-8").splitlines()
                if log_file.exists()
                else []
            )
            return proc, events

    def test_distros_plan_matrix_covers_pr_and_non_pr_without_ecr_primary(self):
        pr_rows = self.run_plan("pull_request")
        push_rows = self.run_plan("push")
        self.assertEqual(
            [row["name"] for row in pr_rows],
            ["archlinux", "ubuntu-24.04", "fedora-latest", "opensuse-tumbleweed"],
        )
        self.assertEqual(
            [row["name"] for row in push_rows],
            [
                "archlinux",
                "ubuntu-24.04",
                "fedora-latest",
                "opensuse-tumbleweed",
                "debian-trixie",
                "almalinux-10",
            ],
        )
        for row in push_rows:
            self.assertFalse(
                row["image"].startswith("public.ecr.aws/"),
                f"{row['name']} still uses ECR as primary: {row['image']}",
            )
            self.assertIn("fallback_image", row)

    def test_primary_pull_success_runs_primary_without_touching_fallback(self):
        proc, events = self.run_smoke_step("primary:1", "fallback:1", [0])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(
            events,
            [
                "pull primary:1",
                "tar -xzf dist/flea-v0.0.0-linux-x86_64.tar.gz -C unpacked",
                "run primary:1",
            ],
        )

    def test_failed_primary_falls_back_and_runs_fallback_image(self):
        proc, events = self.run_smoke_step("primary:1", "fallback:1", [41, 42, 43, 0])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("failed to pull primary:1 after 3 attempts", proc.stderr)
        self.assertEqual(
            events,
            [
                "pull primary:1",
                "sleep 5",
                "pull primary:1",
                "sleep 10",
                "pull primary:1",
                "pull fallback:1",
                "tar -xzf dist/flea-v0.0.0-linux-x86_64.tar.gz -C unpacked",
                "run fallback:1",
            ],
        )

    def test_both_images_failing_exits_nonzero_without_unpack_or_run(self):
        proc, events = self.run_smoke_step(
            "primary:1", "fallback:1", [41, 42, 43, 44, 45, 46]
        )
        self.assertEqual(proc.returncode, 46)
        self.assertIn("failed to pull primary:1 after 3 attempts", proc.stderr)
        self.assertIn("failed to pull fallback:1 after 3 attempts", proc.stderr)
        self.assertFalse(any(e.startswith(("tar ", "run ")) for e in events), events)
        self.assertEqual(
            [e for e in events if e.startswith("pull ")],
            [
                "pull primary:1",
                "pull primary:1",
                "pull primary:1",
                "pull fallback:1",
                "pull fallback:1",
                "pull fallback:1",
            ],
        )

    def test_empty_fallback_tries_only_primary_and_exits_nonzero(self):
        proc, events = self.run_smoke_step("primary:1", "", [51, 52, 53])
        self.assertEqual(proc.returncode, 53)
        self.assertEqual(
            events,
            [
                "pull primary:1",
                "sleep 5",
                "pull primary:1",
                "sleep 10",
                "pull primary:1",
            ],
        )

    def test_failed_docker_run_does_not_retry_fallback(self):
        proc, events = self.run_smoke_step("primary:1", "fallback:1", [0], run_code=27)
        self.assertEqual(proc.returncode, 27)
        self.assertEqual(
            events,
            [
                "pull primary:1",
                "tar -xzf dist/flea-v0.0.0-linux-x86_64.tar.gz -C unpacked",
                "run primary:1",
            ],
        )


if __name__ == "__main__":
    unittest.main()
