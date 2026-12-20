import json, os, select, subprocess, sys, time

flea_bin, probe_dir, partial_home = sys.argv[1:4]
expected_kinds = ("PNG image", "Markdown document", "Rust source code")
custom_kind = "Custom ABC689 document"

def list_kinds(extra_env):
    env = os.environ.copy()
    env.update(extra_env)
    proc = subprocess.Popen(
        [flea_bin, "--backend"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        bufsize=0,
        env=env,
    )
    try:
        request = (json.dumps({"c": "list", "path": probe_dir, "first": 10, "hidden": False}) + "\n").encode()
        proc.stdin.write(request)
        proc.stdin.flush()
        fd = proc.stdout.fileno()
        buf = bytearray()
        deadline = time.monotonic() + 10.0
        rows_msg = None
        # Sample NDJSON reply: {"t":"rows","listing":1,"start":0,"kinds":["PNG image"]}
        while time.monotonic() < deadline and rows_msg is None:
            while b"\n" in buf:
                raw, _, rest = buf.partition(b"\n")
                buf = bytearray(rest)
                msg = json.loads(raw.decode("utf-8"))
                if msg.get("t") == "rows":
                    rows_msg = msg
                    break
            if rows_msg is not None:
                break
            ready, _, _ = select.select([fd], [], [], max(0.05, deadline - time.monotonic()))
            if not ready:
                continue
            chunk = os.read(fd, 65536)
            if not chunk:
                break
            buf.extend(chunk)
        try:
            proc.stdin.write(b'{"c":"quit"}\n')
            proc.stdin.flush()
            proc.stdin.close()
        except BrokenPipeError:
            pass
        proc.wait(timeout=5.0)
        if rows_msg is None:
            sys.exit(f"no rows reply from flea --backend (stderr={proc.stderr.read()!r})")
        return rows_msg.get("kinds", [])
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()

for label, extra, expect_custom in [
    ("default", {}, False),
    ("partial_home", {"XDG_DATA_HOME": partial_home}, True),
]:
    kinds = list_kinds(extra)
    for want in expected_kinds:
        if want not in kinds:
            sys.exit(f"{label}: missing expected MIME kind {want!r} in {kinds!r}")
    if (custom_kind in kinds) != expect_custom:
        sys.exit(f"{label}: custom_kind present={custom_kind in kinds}, expected={expect_custom}, kinds={kinds!r}")
print("MIME_PROBE_DETERMINISTIC_PASS")
