"""What a cleanup or a history step has to leave for later: another program's file, a moved copy, the rest of a list."""
import errno
import os
import time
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
    """Undo restores the folder move. The older Copy Undo cannot inherit ownership of the returned files."""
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
        assert copied["t"] == "error" and tree(dest / name) == changed, (name, copied)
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


def r14_list_checkpoint(fixture, other):
    """A second storage failure leaves the full list and its remaining prefix usable."""
    claims = Path(fixture.env["FLEA_UNDO_DIR"]) / "copy-claims"
    for fault in variants("reopen", "truncate", "write", "save"):
        source, dest = landing(other, f"many-{fault}"), landing(fixture.root, f"copies-{fault}")
        for item in range(600):
            (source / f"file-{item:03}").write_bytes(DATA[:16])
        with fixture.backend() as wire:
            wire.send(c="transfer", op="copy", paths=[str(path) for path in sorted(source.iterdir())], dest=str(dest))
            done, _ = wire.until("transferdone")
            assert done["ok"] == 600, done
        record, = (Path(fixture.env["FLEA_UNDO_DIR"]) / "undo-lists").iterdir()
        before = record.read_bytes()
        fixture.env.update(FLEA_FAULT_SKIP="1", FLEA_FAULT_ONCE="1", FLEA_FAULT_LIST=fault)
        with fixture.backend("open", f"{claims}/", errno.ENOSPC) as wire:
            reply = wire.undo()
            print(f"{fault}: remaining={len(tree(dest))}, {reply}", flush=True)
            assert len(tree(dest)) == 599 and reply.get("undo", {}).get("retry"), (fault, reply)
            assert record.read_bytes() == before, fault
            if fault == "save":
                assert "failed checkpoint: save" in (fixture.root / "backend.stderr").read_text()
                assert wire.undo()["t"] == "undone", fault
        for key in ("FLEA_FAULT_SKIP", "FLEA_FAULT_ONCE", "FLEA_FAULT_LIST"):
            del fixture.env[key]
        if fault != "save":
            with fixture.backend() as wire:
                assert wire.undo()["t"] == "undone", fault
        assert len(tree(source)) == 600 and not tree(dest), fault


def r14_move_back_preserves_old_folder_edits(fixture, other):
    """Test the missing, evicted and recorded ownership cases on both kinds of rename."""
    def snapshot(root):
        return {str(path.relative_to(root)): os.readlink(path) if path.is_symlink() else path.read_bytes()
                for path in root.rglob("*") if path.is_symlink() or path.is_file()}

    for variant in variants("counted-after", "evicted-after", "counted-before", "same-device", "link-before", "mtime-before"):
        source = folder(other, f"source-{variant}")
        dest = landing(fixture.root, f"near-{variant}")
        far = landing(fixture.root if variant == "same-device" else other, f"far-{variant}")
        link = "nested/link"
        if variant == "link-before":
            (source / link).symlink_to("one")
        if variant.startswith("counted") or variant == "same-device":
            fixture.env["FLEA_FAULT_STORE"] = str(errno.ENOSPC)
        with fixture.backend() as wire:
            wire.transfer("copy", source, dest)
            wire.transfer_result(source.name)
        fixture.env.pop("FLEA_FAULT_STORE", None)
        at, moved = dest / source.name, far / source.name
        if variant == "evicted-after":
            for record in (Path(fixture.env["FLEA_UNDO_DIR"]) / "undo-lists").glob("tree-*"):
                record.unlink()
        time.sleep(.03)
        if variant == "link-before":
            (at / link).unlink()
            (at / link).symlink_to("two")
        elif variant == "mtime-before":
            changed = at / "nested/two"
            old = changed.stat()
            changed.write_bytes(b"x" * old.st_size)
            os.utime(changed, ns=(old.st_atime_ns, old.st_mtime_ns - 1_000_000_000))
        elif variant in ("counted-before", "same-device"):
            (at / "nested/two").write_bytes(OLD)
        with fixture.backend() as wire:
            wire.transfer("move", at, far)
            wire.transfer_result(source.name)
        assert not at.exists()
        if variant.endswith("after"):
            time.sleep(.03)
            (moved / "nested/two").write_bytes(OLD)
        edited = snapshot(moved)
        with fixture.backend() as wire:
            moved_result = wire.undo()
            copy_result = wire.undo()
        print(f"{variant}: {moved_result}, {copy_result}", flush=True)
        assert moved_result["t"] == "undone" and copy_result["t"] == "error", variant
        assert snapshot(at) == edited and not moved.exists(), variant
        if variant == "link-before":
            assert os.readlink(at / link) == "two", variant


def r14_duplicate_and_move_back(fixture, other):
    source = folder(fixture.root, "original")
    dest = landing(other, "far-duplicate")
    with fixture.backend() as wire:
        duplicate = wire.request("duplicated", c="duplicate", path=str(source))
        at = Path(duplicate["path"])
        assert at != source
        wire.transfer("move", at, dest)
        wire.transfer_result(at.name)
        assert wire.undo()["t"] == "undone"
        assert wire.undo()["t"] == "error"
        assert tree(at) == tree(source) and not (dest / at.name).exists()


def variants(*all_variants):
    selected = os.getenv("FLEA_R14_VARIANT")
    return [selected] if selected in all_variants else all_variants


def r14_named_file_stage_survives_abandonment(fixture, other):
    for variant in variants("keep-error", "killed"):
        dest = landing(fixture.root, f"abandon-{variant}")
        source = other / variant
        source.write_bytes(DATA)
        aside = fixture.root / "prior-stage"
        fixture.env.update(FLEA_FAULT_NO_TMPFILE="1", FLEA_FAULT_SWAP_ASIDE=str(aside), FLEA_FAULT_ABANDON=variant)
        with fixture.backend("write", f"{dest}/", "kill" if variant == "killed" else errno.EIO) as wire:
            wire.transfer("copy", source, dest)
            if variant == "killed":
                wire.until("eof")
            else:
                done, seen = wire.until("transferdone")
                assert not done["ok"] and any("could not be renamed" in row.get("err", "") for row in seen), seen
        candidate, = dest.glob(".flea-part-*")
        assert candidate.read_bytes() == b"theirs"
        for key in ("FLEA_FAULT_NO_TMPFILE", "FLEA_FAULT_SWAP_ASIDE", "FLEA_FAULT_ABANDON"):
            del fixture.env[key]
        next_file = other / "next"
        next_file.write_bytes(DATA)
        with fixture.backend() as wire:
            wire.transfer("copy", next_file, dest)
            wire.transfer_result(next_file.name)
        assert candidate.is_file() and candidate.read_bytes() == b"theirs", variant


def r14_late_swap_during_file_discard(fixture, other):
    source, dest = other / "file", landing(fixture.root, "discard")
    source.write_bytes(DATA)
    aside = fixture.root / "original-file-stage"
    fixture.env.update(FLEA_FAULT_NO_TMPFILE="1", FLEA_FAULT_SWAP_ASIDE=str(aside), FLEA_FAULT_SWAP_LEAF=".flea-part-")
    with fixture.backend("write", f"{dest}/", errno.EIO) as wire:
        wire.transfer("copy", source, dest)
        done, _ = wire.until("transferdone")
    assert not done["ok"] and aside.is_file()
    assert b"theirs" in tree(dest).values()


def r14_late_swap_during_public_tree_cancel(fixture, other):
    source, dest = landing(other, "tree"), landing(fixture.root, "in-place")
    for name in ("one", "two"):
        (source / name).write_bytes(DATA * 8)
    first, second = os.listdir(source)
    target = dest / source.name
    aside = fixture.root / "original-child"
    fixture.env.update(FLEA_FAULT_FUSE=str(dest), FLEA_FAULT_SWAP_ASIDE=str(aside), FLEA_FAULT_SWAP_LEAF=first,
                       FLEA_FAULT_SWAP_ROOT=source.name, FLEA_FAULT_CANCEL_AFTER_STOP="1", FLEA_FAULT_ONCE="1")
    with fixture.backend("write", target / second, "resume") as wire:
        wire.transfer("copy", source, dest)
        wire.wait_stopped()
        wire.send(c="transfercancel", id=1)
        wire.resume()
        done, _ = wire.until("transferdone")
    assert done["cancelled"] and aside.is_file(), done
    assert (target / first).is_file() and (target / first).read_bytes() == b"theirs"


def r14_unknown_link_mount_preserves_the_replacement(fixture, other):
    for variant in variants("different-length", "same-length"):
        same = variant == "same-length"
        public = landing(fixture.root, f"link-{variant}")
        dest = landing(public, "a") if same else public
        source = other / variant
        target = dest / source.name
        shown, actual, served = ("../two", "/s/two", "/s") if same else ("two", "/srv/two", "/srv")
        source.symlink_to(shown)
        device = dest.stat().st_dev
        table = fixture.root / "mountinfo"
        table.write_text(f"9999 1 {os.major(device)}:{os.minor(device)} / {public} rw - fuse.sshfs host:{served} rw\n")
        fixture.env.update(FLEA_FAULT_MOUNTS=str(table), FLEA_FAULT_FUSE=str(dest),
                           FLEA_FAULT_SHOWN_ON=str(dest), FLEA_FAULT_SHOWN=f"{actual}={shown}",
                           FLEA_FAULT_MOUNTINFO="1", FLEA_FAULT_ONCE="1")
        with fixture.backend("linked", target, "resume") as wire:
            wire.transfer("copy", source, dest)
            wire.wait_stopped()
            target.unlink()
            target.symlink_to(actual)
            # The mount snapshot expires before made asks for it.
            time.sleep(1.1)
            wire.resume()
            done, _ = wire.until("transferdone")
            assert done["ok"] == 1, done
        del fixture.env["FLEA_FAULT_MOUNTINFO"]
        with fixture.backend() as wire:
            result = wire.undo()
        print(f"{variant}: {result}, kept={target.is_symlink()}", flush=True)
        assert target.is_symlink() and os.readlink(target) == actual, (variant, result)
        assert result["t"] == "error" and "did not show where a copied link leads" in result["msg"], (variant, result)


CASES = (sweep_keeps_replaced_link, copy_undone_after_move_between_drives, undo_list_goes_on_after_unsaved_claim,
         r14_list_checkpoint, r14_move_back_preserves_old_folder_edits, r14_duplicate_and_move_back,
         r14_named_file_stage_survives_abandonment, r14_late_swap_during_file_discard,
         r14_late_swap_during_public_tree_cancel, r14_unknown_link_mount_preserves_the_replacement)
