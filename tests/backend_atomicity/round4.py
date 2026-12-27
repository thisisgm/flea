"""Round 4 wire regressions. Run FUSE cases in an isolated mount namespace."""

import os
import select

from remote_and_inflight import Wire, held_rg, main, mount


def server_create_during_first_scan(flea, root, poll_first):
    with mount(root) as (pane, upper), held_rg(root, pane) as (_, path, ready, release):
        (pane / "hit.txt").write_text("needle before\n")
        with Wire(flea, root, path) as wire:
            wire.list(pane)
            assert not wire.receive(timeout=1)
            wire.contents(pane, count=4)
            assert select.select([ready], [], [], 5)[0], "ripgrep did not reach the barrier"
            assert os.read(ready, 1) == b"x"
            mtime = pane.stat().st_mtime
            (upper / "server.txt").write_text("needle on the server\n")
            (upper / ".unheld").touch()
            os.utime(upper, (mtime + 50, mtime + 50))
            if poll_first:
                notice = wire.receive(timeout=8, until="changed")
                assert notice[-1]["path"] == str(pane), notice
            os.write(release, b"go\n")
            first = wire.receive(until="searched")
            assert first[-1]["gen"] == 7 and first[-1]["n"] == 1, first
            if not poll_first:
                assert all(item["t"] != "changed" for item in first), first
            correction = wire.receive(timeout=11)
            assert [item["t"] for item in correction] == [
                "contentsmatches", "listed", "rows", "searched"
            ], correction
            assert correction[-1]["gen"] == 7 and correction[-1]["n"] == 2, correction
            assert [row["n"] for row in correction[-2]["rows"]] == ["hit.txt", "server.txt"], correction


def permission_batch_refresh(flea, root, pane, nested, mode):
    folder = pane / "sub" if nested else pane
    folder.mkdir(parents=True, exist_ok=True)
    hit = folder / "hit.txt"
    hit.write_text("needle\n")
    hit.chmod(0o644)
    with Wire(flea, root) as wire:
        wire.contents(pane, count=4)
        first = wire.receive(until="searched")
        assert first[-1]["gen"] == 7 and first[-1]["n"] == 1, first
        assert first[-2]["rows"][0]["p"] & 0o777 == 0o644, first
        wire.send("permissionsBatch", paths=[str(hit)], modes=[mode], id=7)
        receipt = wire.receive(until="permissions")
        assert receipt[-1]["ok"], receipt
        assert hit.stat().st_mode & 0o777 == int(mode, 8)
        batch = receipt[:-1] + wire.receive(timeout=2)
        updates = [item for item in batch if item["t"] == "searched"]
        assert len(updates) == 1 and updates[0]["gen"] == 7, batch
        rows = [row for item in batch if item["t"] == "rows" for row in item["rows"]]
        if mode == "000":
            assert not rows and updates[0]["n"] == 0, batch
            assert updates[0]["partial_reason"] == "unreadable", batch
        else:
            assert len(rows) == 1 and rows[0]["p"] & 0o777 == 0o600, batch


def remote_permission_metadata(flea, root):
    with mount(root) as (pane, _):
        permission_batch_refresh(flea, root, pane, True, "600")


CASES = {
    "server-create-before-first-publication-poll-first": lambda flea, root: server_create_during_first_scan(flea, root, True),
    "server-create-before-first-publication-release-first": lambda flea, root: server_create_during_first_scan(flea, root, False),
    "nested-permissions-membership": lambda flea, root: permission_batch_refresh(flea, root, root / "pane", True, "000"),
    "nested-permissions-metadata": lambda flea, root: permission_batch_refresh(flea, root, root / "pane", True, "600"),
    "direct-permissions-once": lambda flea, root: permission_batch_refresh(flea, root, root / "pane", False, "600"),
    "remote-nested-permissions-metadata": remote_permission_metadata,
}


if __name__ == "__main__":
    raise SystemExit(main(CASES, __doc__))
