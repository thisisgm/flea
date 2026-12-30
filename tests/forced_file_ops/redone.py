"""A cross-device folder move that is redone and refused, and the Undo that follows it."""
from contextlib import contextmanager
import os
from pathlib import Path
import time

from ownership import folder, landing, mounted
from publication import replace_late
from recovery_r3 import swap_in_one_tick
from transfers import DATA, OLD, tree


def taken_back(wire, op, source, dest, link=False):
    """Transfers the folder or link and undoes that, so a redo has it to do again."""
    wire.transfer(op, source, dest)
    wire.transfer_result(source.name)
    assert wire.undo()["t"] == "undone" and (source.is_symlink() if link else source.is_dir()) and not os.listdir(dest)


def redo_refused(fixture, source, dest, change, call="renamed", at=None):
    """Moves the folder, takes it back, and redoes the move with `change` run where the backend stops."""
    target = dest / source.name
    with fixture.backend() as wire:
        taken_back(wire, "move", source, dest)
    fixture.env["FLEA_FAULT_ONCE"] = "1"
    with fixture.backend(call, at or f"{dest}/", "resume") as wire:
        wire.send(c="redo")
        wire.wait_stopped()
        change(target)
        wire.resume()
        reply, _ = wire.until("redone", "error")
        assert reply["t"] == "error" and "both kept" in reply["msg"], reply
        return reply, wire.undo()


def redo_move_undo_keeps_replacement(fixture, other):
    """Another file takes a child's place just after the redone folder gets its name: as it is, with the folder's date put
    back, and in a subfolder with a new date on the folder."""
    def nested(target):
        replace_late(target, "nested/two", True)
        os.utime(target)

    changes = {
        "plain": ("one", lambda target: replace_late(target, "one", False)),
        "hidden": ("one", lambda target: replace_late(target, "one", True)),
        "nested": ("nested/two", nested),
    }
    for name, (child, change) in changes.items():
        source, dest = folder(other, name), landing(fixture.root, f"redone-{name}")
        before = tree(source)
        redone, reply = redo_refused(fixture, source, dest, change)
        assert tree(dest / name) == {**before, child: OLD}, (name, redone, reply)
        assert tree(source) == before and reply["t"] == "error", (name, redone, reply)
        assert "the destination changed" in redone["msg"], (name, redone)


def redo_move_undo_clears_own_copy(fixture, other):
    """The source gained a file, so the redone move is refused with its copy whole, and Undo takes that copy back. On a FUSE
    drive only its records in the history tell whose files they are."""
    for name, drive in (("local", None), ("fuse", "FLEA_FAULT_FUSE")):
        source, dest = folder(other, name), landing(fixture.root, f"kept-{name}")
        before = tree(source)
        source.chmod(0o750)
        call, at = "renamed", None
        if drive:
            fixture.env[drive] = str(dest)
            names = [{"nested": "nested/two"}.get(entry, entry) for entry in os.listdir(source)]
            call, at = "closed", dest / name / names[-1]

        def gain(_):
            time.sleep(0.02)
            (source / "gained").write_bytes(DATA)

        redone, reply = redo_refused(fixture, source, dest, gain, call, at)
        assert reply["t"] == "undone" and tree(dest) == {}, (redone, reply, list(dest.iterdir()))
        assert tree(source) == {**before, "gained": DATA}, name
        if drive:
            del fixture.env[drive]


def put_after(fixture, target, theirs, to):
    """The file `theirs` is moved to `to` by another program as soon as the folder `target` has its name."""
    fixture.env.update(FLEA_FAULT_PUT_AFTER=str(target), FLEA_FAULT_PUT_FROM=str(theirs), FLEA_FAULT_PUT_TO=str(to))


def redo_move_undo_keeps_same_tick_replacement(fixture, other):
    """Another program puts its file in a subfolder as soon as the redone folder has its name, mostly in the same clock tick.
    No change time tells the file apart then, only the copy's records."""
    same_tick, wanted = 0, 3
    for index in range(40):
        source, dest = folder(other, f"tick-{index}"), landing(fixture.root, f"tick-{index}")
        before, theirs, target = tree(source), dest / "theirs", dest / source.name
        with fixture.backend() as wire:
            taken_back(wire, "move", source, dest)
        theirs.write_bytes(OLD)
        put_after(fixture, target, theirs, target / "nested/two")
        with fixture.backend() as wire:
            wire.send(c="redo")
            redone, _ = wire.until("redone", "error")
            tick = target.stat().st_ctime_ns == (target / "nested/two").stat().st_ctime_ns
            reply = wire.undo()
        assert redone["t"] == "error" and "the destination changed" in redone["msg"], (index, tick, redone)
        assert tree(source) == before and tree(target) == {**before, "nested/two": OLD}, (index, tick, redone, reply)
        assert reply["t"] == "error", (index, tick, reply)
        same_tick += tick
        if same_tick == wanted:
            break
    print(f"same_tick_refused={same_tick} of {index + 1}", flush=True)
    assert same_tick == wanted, "too few files came in the folder's own clock tick"


def redo_copy_undo_keeps_replacement(fixture, other):
    """Another program takes the redone folder's name, or a nested file's place in the folder's own clock tick, just after
    the folder is public. The redo succeeds, and Undo leaves what it did not put there."""
    def whole(target):
        target.rename(target.parent / "aside")
        target.mkdir()
        (target / "theirs").write_bytes(OLD)

    changes = {
        "whole": (whole, Path("theirs")),
        "nested": (lambda target: swap_in_one_tick(target, target.parent / "aside", "nested/two"), Path("nested/two")),
    }
    for name, (change, child) in changes.items():
        source, dest = folder(other, name), landing(fixture.root, f"again-{name}")
        before = tree(source)
        with fixture.backend() as wire:
            taken_back(wire, "copy", source, dest)
        fixture.env["FLEA_FAULT_ONCE"] = "1"
        with fixture.backend("renamed", f"{dest}/", "resume") as wire:
            wire.send(c="redo")
            wire.wait_stopped()
            change(dest / name)
            wire.resume()
            redone, _ = wire.until("redone", "error")
            reply = wire.undo()
        theirs = dest / name / child
        assert theirs.is_file() and theirs.read_bytes() == OLD, (name, redone, reply)
        assert (redone["t"], reply["t"]) == ("redone", "error") and tree(source) == before, (name, redone, reply)


def redo_undo_clears_half_removed_copy(fixture, other):
    """A redo fails on a file it cannot read, and the drive fails partway through the removal of its hidden folder. Undo takes
    back what is left there."""
    for op in ("copy", "move"):
        for gone in (0, 1):
            name = f"{op}-{gone}"
            source, dest = folder(other, name), landing(fixture.root, f"half-{name}")
            # The folder is read in its own order, so every subfolder has a readable file before the closed one.
            for item in range(4):
                (source / f"nested/file-{item}").write_bytes(DATA)
            with fixture.backend() as wire:
                taken_back(wire, op, source, dest)
            before = tree(source)
            closed = source / "nested" / os.listdir(source / "nested")[-1]
            closed.chmod(0)
            fixture.env["FLEA_FAULT_CLEANUP"] = str(gone)
            with fixture.backend() as wire:
                wire.send(c="redo")
                redone, _ = wire.until("redone", "error")
            del fixture.env["FLEA_FAULT_CLEANUP"]
            hidden = os.listdir(dest)
            assert redone["t"] == "error" and len(hidden) == 1 and hidden[0].startswith(".flea-part-"), (redone, hidden)
            assert "undo cannot remove" not in redone["msg"], (name, redone)
            with fixture.backend() as wire:
                reply = wire.undo()
            closed.chmod(0o600)
            assert reply["t"] == "undone" and tree(dest) == {}, (name, redone, reply, os.listdir(dest))
            assert tree(source) == before, name


def link_source(other, name, target, nested):
    """A link, or a folder with that link in its subfolder, and where the link is below the item's own folder."""
    if not nested:
        (other / name).symlink_to(target)
        return other / name, Path(name)
    source = folder(other, name)
    (source / "nested/link").symlink_to(target)
    return source, Path(name, "nested/link")


def replaced_link(fixture, wire, op, redo, item, change, lands):
    """Runs the operation up to a new link, where `change` takes the link's place, and then an Undo. `lands` is whether the
    operation still reports success."""
    source, dest, at = item
    if redo:
        wire.send(c="redo")
    else:
        wire.transfer(op, source, dest)
    wire.wait_stopped()
    # A link in a folder is still under the folder's hidden name.
    place = dest / at if len(at.parts) == 1 else next(dest.rglob("link"))
    place.unlink()
    change(place)
    wire.resume()
    done, seen = wire.until("redone", "error") if redo else wire.until("transferdone")
    assert (done["t"] == "redone" if redo else done["ok"] == 1) == lands, (item, seen)
    return seen, wire.undo()


def same(change, path):
    """Whether `path` is what `change` makes."""
    if path.is_symlink():
        return change.__name__ == "relink" and os.readlink(path) == change.target
    return change.__name__ == "write" and path.read_bytes() == OLD


def write(place):
    place.write_bytes(OLD)


def to(target):
    def relink(place):
        os.symlink(target, place)

    relink.target = target
    return relink


# An sshfs drive that serves /srv, one that does not say where its folder is, and a drive of another kind.
SSHFS, HOME, OTHER = "fuse.sshfs me@nas:/srv", "fuse.sshfs me@nas:", "fuse.other nas:/srv"
EVERY = (("copy", False), ("move", False), ("copy", True), ("move", True))


def linked(fixture, other, op, redo=False, target="two", changes=None, label="plain", drive=None, lands=False, below=""):
    """Another program's item takes the name of a copied link before the copy looks at it. Undo leaves that item alone, and a
    move keeps its source. The item goes to the folder `below` of the drive, or to its root."""
    for nested in (False, True):
        for index, change in enumerate(changes(nested) if changes else (write, to(f"{target}/"))):
            name = f"link-{label}-{op}-{redo}-{nested}-{index}"
            source, at = link_source(other, name, target, nested)
            root = landing(fixture.root, f"to-{name}")
            dest = landing(root, below) if below else root
            before = sorted(os.listdir(source)) if nested else None
            if redo:
                with fixture.backend() as wire:
                    taken_back(wire, op, source, dest, link=not nested)
            with drive_table(fixture, root, drive):
                fixture.env["FLEA_FAULT_ONCE"] = "1"
                with fixture.backend("linked", f"{dest}/" if nested else dest / at, "resume") as wire:
                    seen, reply = replaced_link(fixture, wire, op, redo, (source, dest, at), change, lands)
                del fixture.env["FLEA_FAULT_ONCE"]
            assert same(change, dest / at), (name, seen, reply)
            assert os.readlink(other / at) == target and (not nested or sorted(os.listdir(source)) == before), (name, seen)


@contextmanager
def drive_table(fixture, dest, drive):
    """The mount table with `drive` at `dest`, and the drive's own answers for the links there."""
    if drive:
        fixture.env.update(FLEA_FAULT_MOUNTS=mounted(fixture, dest, drive, match_device=True),
                           FLEA_FAULT_SHOWN_ON=str(dest), FLEA_FAULT_FUSE=str(dest))
    yield
    for key in ("FLEA_FAULT_MOUNTS", "FLEA_FAULT_SHOWN_ON", "FLEA_FAULT_FUSE"):
        fixture.env.pop(key, None)


def copy_undo_keeps_replaced_link(fixture, other):
    linked(fixture, other, "copy")


def redo_copy_undo_keeps_replaced_link(fixture, other):
    linked(fixture, other, "copy", True)


def move_keeps_source_of_replaced_link(fixture, other):
    linked(fixture, other, "move")
    linked(fixture, other, "move", True)


def shown_differently(fixture, other, label, target, answer, drive=SSHFS, told=True):
    """The drive shows a link's target in another way than it was stored. When that way still tells the link, every operation
    takes it and Undo takes a copied one back. When it does not, the copy lands and Undo leaves it, and a move keeps both. The
    undo of a move has to read the target from the drive, so what it does there is the drive's own answer."""
    for op, redo in EVERY:
        for nested in (False, True):
            name = f"shown-{label}-{op}-{redo}-{nested}"
            source, at = link_source(other, name, target, nested)
            if nested:
                source.chmod(0o755)
                (source / "nested").chmod(0o755)
            dest = landing(fixture.root, f"to-{name}")
            before = sorted(os.listdir(source)) if nested else None
            fixture.env["FLEA_FAULT_SHOWN"] = f"{target}={answer(nested)}"
            if redo:
                with fixture.backend() as wire:
                    taken_back(wire, op, source, dest, link=not nested)
            with drive_table(fixture, dest, drive), fixture.backend() as wire:
                if redo:
                    wire.send(c="redo")
                    done, seen = wire.until("redone", "error")
                else:
                    wire.transfer(op, source, dest)
                    done, seen = wire.until("transferdone")
                landed = done["t"] == "redone" if redo else done["ok"] == 1
                assert landed == (told or op == "copy"), (name, seen)
                assert os.readlink(dest / at) == target and os.path.lexists(source) == (op == "copy" or not told), (name, seen)
                if op == "copy" and told:
                    reply = wire.undo()
                    assert reply["t"] == "undone" and not os.listdir(dest), (name, reply)
            if not told:
                # The history says so after a restart as well.
                with drive_table(fixture, dest, drive), fixture.backend() as wire:
                    reply = wire.undo()
                assert os.readlink(dest / at) == target, (name, reply)
                why = "could not verify every item" if nested else "did not show where a copied link leads"
                assert op == "move" or why in reply["msg"], (name, reply)
            if op == "copy" or not told:
                assert os.readlink(other / at) == target and (not nested or sorted(os.listdir(source)) == before), name


def link_target_not_shown(fixture, other):
    """sshfs refuses to show a target that leads out of the drive. The length of the link tells some other links from it, and
    not one of the same length, so neither Undo nor a move removes anything by it."""
    for index, (target, alike) in enumerate((("/elsewhere/two", "/elsewhere/one"), ("../two", "../one"))):
        shown_differently(fixture, other, f"hidden-{index}", target, lambda _: "!13", told=False)
        longer = f"{target}s"
        fixture.env["FLEA_FAULT_SHOWN"] = "\n".join(f"{link}=!13" for link in (target, longer, alike))
        for op, redo in EVERY:
            linked(fixture, other, op, redo, target, lambda _: (write, to(longer)), f"hidden-{index}", SSHFS)
            linked(fixture, other, op, redo, target, lambda _: (to(alike),), f"alike-{index}", SSHFS, op == "copy")


def link_refused_on_other_drive(fixture, other):
    """Only sshfs hides a target. A link that cannot be read on another drive is not taken for the copied one by its length."""
    target, alike = "/elsewhere/two", "/elsewhere/one"
    fixture.env["FLEA_FAULT_SHOWN"] = f"{target}=!13\n{alike}=!13"
    for op, redo in EVERY:
        linked(fixture, other, op, redo, target, lambda _: (to(alike),), "other", OTHER)


def way(nested, leaf="two"):
    return f"../../{leaf}" if nested else leaf


def link_target_rewritten(fixture, other):
    """sshfs can show an absolute target as the way from the link to it. Another link shows another way."""
    shown_differently(fixture, other, "way", "/srv/two", way)
    shown_differently(fixture, other, "home", "/srv/two", way, HOME, False)
    for op, redo in EVERY:
        for nested in (False, True):
            fixture.env["FLEA_FAULT_SHOWN"] = f"/srv/two={way(nested)}\n/srv/one={way(nested, 'one')}"
            changes = (write, to("/srv/one"))
            linked(fixture, other, op, redo, "/srv/two", lambda inside: changes if inside == nested else (), "way", SSHFS)


def link_with_padded_target_is_another(fixture, other):
    """A relative link that leads to the same place, padded with slashes to the same length, is still another link."""
    fixture.env["FLEA_FAULT_SHOWN"] = "/srv/two=two"
    for drive in (SSHFS, HOME):
        for op, redo in EVERY:
            label = f"padded-{drive == HOME}"
            linked(fixture, other, op, redo, "/srv/two", lambda inside: () if inside else (to("two/////"),), label, drive)


def absolute_link_shown_as_the_relative_one(fixture, other):
    """With transform_symlinks a drive shows an absolute target as the way to it, which can be just what the copied relative link
    says. The stored length tells some of the two apart. Where it is the same, the copied link is not proven."""
    fixture.env["FLEA_FAULT_SHOWN"] = "/srv/two=two\n/s/two=../two"
    for op, redo in EVERY:
        linked(fixture, other, op, redo, "two", lambda inside: () if inside else (to("/srv/two"),), "absolute", SSHFS)
        linked(fixture, other, op, redo, "../two", lambda inside: () if inside else (to("/s/two"),), "equal",
               "fuse.sshfs me@nas:/s", op == "copy", "a")


def move_undo_keeps_replaced_folder(fixture, other):
    """Another folder takes the moved folder's name just after the source is gone. It is not the moved one, so Undo leaves it
    there."""
    source, dest = folder(other, "item"), landing(fixture.root, "moved")
    before, target = tree(source), dest / source.name
    with fixture.backend("removed", source, "resume") as wire:
        wire.transfer("move", source, dest)
        wire.wait_stopped()
        target.rename(dest / "aside")
        target.mkdir()
        (target / "theirs").write_bytes(OLD)
        wire.resume()
        done, _ = wire.until("transferdone")
        reply = wire.undo()
    assert tree(target) == {"theirs": OLD} and tree(dest / "aside") == before, (done, reply)
    assert reply["t"] == "error" and not source.exists(), (done, reply)


CASES = (
    redo_move_undo_keeps_replacement, redo_move_undo_clears_own_copy, redo_move_undo_keeps_same_tick_replacement,
    redo_copy_undo_keeps_replacement, redo_undo_clears_half_removed_copy, copy_undo_keeps_replaced_link,
    redo_copy_undo_keeps_replaced_link, move_undo_keeps_replaced_folder, move_keeps_source_of_replaced_link,
    link_target_not_shown, link_refused_on_other_drive, link_target_rewritten, link_with_padded_target_is_another,
    absolute_link_shown_as_the_relative_one,
)
