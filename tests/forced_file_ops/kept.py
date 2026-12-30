"""What a cleanup or a history step has to leave for later: another program's file, a moved copy, the rest of a list."""
import errno
import os
from pathlib import Path

from ownership import folder, landing
from transfers import DATA, OLD, tree


def swap_link(dest):
    """Another program's file takes the place of the link in the copy's hidden folder, which is the answer."""
    link = next(dest.rglob("link"))
    link.unlink()
    link.write_bytes(OLD)
    return link.parent.parent


def sweep_keeps_replaced_link(fixture, other):
    """A copy leaves another program's file in its hidden folder: the name that would keep the folder is taken, the rename to it
    is refused, or Flea dies first. The next copy to that place does not sweep the file away with the leftovers of a dead one."""
    for how in ("taken", "refused", "killed"):
        source, dest = folder(other, how), landing(fixture.root, f"swept-{how}")
        (source / "nested/link").symlink_to("nowhere")
        before = sorted(os.listdir(source / "nested"))
        with fixture.backend("linked", f"{dest}/", "kill" if how == "killed" else "resume") as wire:
            wire.transfer("copy", source, dest)
            if how == "killed":
                wire.until("eof")
                swap_link(dest)
            else:
                wire.wait_stopped()
                hidden = swap_link(dest)
                if how == "taken":
                    (dest / f"{hidden.name}-kept").write_bytes(DATA)
                    # The copy fails at its own name, which is taken as well by now.
                    (dest / how).write_bytes(DATA)
                else:
                    dest.chmod(0o500)
                wire.resume()
                done, seen = wire.until("transferdone")
                dest.chmod(0o700)
                assert done["ok"] == 0, seen
        assert OLD in tree(dest).values(), how
        with fixture.backend() as wire:
            wire.transfer("copy", folder(other, f"{how}-next"), dest)
            wire.transfer_result(f"{how}-next")
        assert OLD in tree(dest).values(), (how, sorted(tree(dest)))
        assert sorted(os.listdir(source / "nested")) == before, how


def copy_undone_after_move_between_drives(fixture, other):
    """A copied folder moves to another drive and Undo brings it back as new files. The Undo of the copy then takes it, unless
    another program changed or added a file on the way."""
    def edit(target):
        (target / "nested/two").write_bytes(OLD)

    def add(target):
        (target / "added").write_bytes(OLD)

    for name, change, restart in (("same", None, False), ("again", None, True), ("edited", edit, False), ("added", add, True)):
        source, dest, far = folder(other, name), landing(fixture.root, f"near-{name}"), landing(other, f"far-{name}")
        before = tree(source)
        with fixture.backend() as wire:
            wire.transfer("copy", source, dest)
            wire.transfer_result(name)
            wire.transfer("move", dest / name, far)
            wire.transfer_result(name)
            assert tree(far / name) == before and tree(dest) == {}
            if change:
                change(far / name)
            changed = tree(far / name)
            if not restart:
                moved, copied = wire.undo(), wire.undo()
        if restart:
            # Another window reads the records from the history.
            with fixture.backend() as wire:
                moved = wire.undo()
            with fixture.backend() as wire:
                copied = wire.undo()
        assert moved["t"] == "undone" and tree(far) == {}, (name, moved)
        if change:
            assert copied["t"] == "error" and tree(dest / name) == changed, (name, copied)
        else:
            assert copied["t"] == "undone" and tree(dest) == {}, (name, copied)
        assert tree(source) == before, name


def undo_list_goes_on_after_unsaved_claim(fixture, other):
    """The drive that keeps the recovery records is full after some of many copied files are gone, and a later Undo goes on with
    the others. From 512 files on their records are one list, and a few have an entry each."""
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    for count in (600, 20):
        source, dest = landing(other, f"many-{count}"), landing(fixture.root, f"copies-{count}")
        for item in range(count):
            (source / f"file-{item:03}").write_bytes(DATA[:64])
        before, left = tree(source), count
        with fixture.backend() as wire:
            wire.send(c="transfer", op="copy", paths=[str(source / name) for name in sorted(before)], dest=str(dest))
            done, _ = wire.until("transferdone")
            assert done["ok"] == count and tree(dest) == before, done
        for gone in (1, 3):
            fixture.env["FLEA_FAULT_SKIP"] = str(gone)
            with fixture.backend("open", f"{claims}/", errno.ENOSPC) as wire:
                reply = wire.undo()
            left -= gone
            assert reply["t"] == "error" and "recovery record" in reply["msg"], reply
            assert len(tree(dest)) == left and reply.get("undo", {}).get("retry"), (count, len(tree(dest)), reply)
        del fixture.env["FLEA_FAULT_SKIP"]
        with fixture.backend() as wire:
            reply = wire.undo()
            assert reply["t"] == "undone" and tree(dest) == {}, (count, reply, len(tree(dest)))
        assert tree(source) == before


CASES = (sweep_keeps_replaced_link, copy_undone_after_move_between_drives, undo_list_goes_on_after_unsaved_claim)
