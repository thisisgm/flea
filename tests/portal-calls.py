from concurrent.futures import ThreadPoolExecutor
import fcntl
import json
import os
import signal
import sys
import time
from pathlib import Path
from urllib.parse import quote, unquote_to_bytes, urlsplit

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

BACKEND = "org.freedesktop.impl.portal.desktop.flea"
OBJECT_PATH = "/org/freedesktop/portal/desktop"
CHOOSER = "org.freedesktop.impl.portal.FileChooser"
# A caller waits 600 s for a response; ten seconds is long enough to tell answered from never.
CALL_TIMEOUT_MS = 10000
READY_TIMEOUT_SEC = 15

capture = os.environ["FLEA_PORTAL_CAPTURE"]
folder = os.environ["FLEA_PORTAL_FOLDER"]
fixture = os.path.dirname(folder)
last_results = {}
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)


def guard(path):
    assert path and os.path.isabs(path)
    assert os.path.isfile(os.path.join(fixture, ".flea-test-sandbox"))
    assert os.path.commonpath([os.path.realpath(path), fixture]) == fixture and os.path.realpath(path) != fixture
    return path


def owns_the_name():
    reply = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                          "ListNames", None, None, Gio.DBusCallFlags.NONE, 5000, None)
    return BACKEND in reply.unpack()[0]


# The suite spawned the backend a moment ago and there is no service file to activate it, so nothing
# below may run before it owns its name.
deadline = time.monotonic() + READY_TIMEOUT_SEC
while not owns_the_name():
    if time.monotonic() > deadline:
        print("ready never")
        sys.exit(1)
    time.sleep(0.2)


# One request: the capture is emptied first, so what is read back is this call's own and never the
# one before it. Returns the response code, or "unanswered" for the reply that never arrived.
def ask(method, options, token, answer=None, parent="", timeout=CALL_TIMEOUT_MS):
    global last_results
    last_results = {}
    guard(os.path.join(fixture, "run"))
    with open(guard(os.path.join(fixture, "answer.json")), "w") as output:
        json.dump({"response": 1} if answer is None else answer, output)
    with open(guard(capture), "w"):
        pass
    handle = "%s/request/fleaportaltest/%s" % (OBJECT_PATH, token)
    try:
        reply = bus.call_sync(BACKEND, OBJECT_PATH, CHOOSER, method,
                              GLib.Variant("(osssa{sv})", (handle, "portal.sh", parent, "portal.sh", options)),
                              None, Gio.DBusCallFlags.NONE, timeout, None)
    except GLib.Error:
        return "unanswered", {}
    last_results = reply.unpack()[1]
    try:
        with open(capture, "r", encoding="utf-8") as handle_file:
            return str(reply.unpack()[0]), json.load(handle_file)
    except (OSError, ValueError):
        return str(reply.unpack()[0]), {}


def said(value):
    return value if value else "(none)"


def bytestring(text):
    return GLib.Variant("ay", text.encode("utf-8") + b"\0")


code, req = ask("OpenFile", {"current_folder": bytestring(folder)}, "open")
print("open %s %s" % (code, said(req.get("folder", ""))))

# Alternate optional visibility requests to verify boolean overrides and absence without retained state.
for method in ("OpenFile", "SaveFile", "SaveFiles"):
    seed = {"files": GLib.Variant("aay", [b"sample.txt\0"])} if method == "SaveFiles" else {}
    for token, option in (("true", GLib.Variant("b", True)), ("absent", None),
                          ("false", GLib.Variant("b", False)), ("again", None),
                          ("string", GLib.Variant("s", "true")), ("number", GLib.Variant("i", 1))):
        code, req = ask(method, seed if option is None else {**seed, "show_hidden": option}, method + token)
        print("hidden%s%s %s %s" % (method, token, code, json.dumps(req.get("hidden", "absent"))))

# Chromium's File System Access request names its window and modal, and no filters (issue #445).
handle = "wayland:0f1c6c0a-6a0e-4b57-9d0e-3f5b8c1d2e4f"
for method in ("OpenFile", "SaveFile", "SaveFiles"):
    seed = {"files": GLib.Variant("aay", [b"sample.txt\0"])} if method == "SaveFiles" else {}
    for token, parent, options in (("wayland", handle, {"modal": GLib.Variant("b", True)}),
                                   ("modeless", handle, {"modal": GLib.Variant("b", False)}),
                                   ("x11", "x11:2a00007", {}), ("control", "wayland:a\tb", {}), ("none", "", {})):
        code, req = ask(method, {**seed, **options}, "parent" + method + token, None, parent)
        print("parent%s%s %s %s %s" % (method, token, code, said(req.get("parent_window")), req.get("modal")))

uri = "file://" + folder + "/subt%C3%ADtulo%20uno.ooona"
linger = guard(os.path.join(fixture, "linger"))
with open(linger, "w") as output:
    output.write("0.3")
code, req = ask("OpenFile", {"current_folder": bytestring(folder), "modal": GLib.Variant("b", True)}, "access",
                {"response": 0, "uris": [uri], "filter": -1}, handle)
with open(linger) as output:
    print("access %s %s %s" % (code, output.read(), last_results == {"uris": [uri]}))
os.remove(linger)

code, req = ask("SaveFile", {"current_folder": bytestring(folder),
                             "current_file": bytestring(folder + "/notes.md")}, "save")
print("save %s %s %s" % (code, said(req.get("folder", "")), said(req.get("file", ""))))

code, req = ask("SaveFiles", {"current_folder": bytestring(folder),
                              "files": GLib.Variant("aay", [b"one.txt\0", b"two.txt\0"])}, "savefiles")
print("savefiles %s %s" % (code, said(",".join(req.get("files", [])))))

chosen = Path(guard(os.path.join(fixture, "chosen #%")))
chosen.mkdir()
folder_answer = {"response": 0, "uris": [chosen.as_uri()]}


# An app writes every returned file in order, so each must keep its own text.
def writes_survive(uris):
    paths = [guard(os.fsdecode(unquote_to_bytes(urlsplit(uri).path))) for uri in uris]
    try:
        for index, path in enumerate(paths):
            Path(path).write_text(f"file {index}")
        return [Path(path).read_text() for path in paths] == [f"file {index}" for index in range(len(paths))]
    except OSError as error:
        print("  expected to write %r, got %s" % (paths, error))
        return False
    finally:
        for path in paths:
            Path(path).unlink(missing_ok=True)


def save_files(token, names, expected, answer=folder_answer, opened=True):
    options = {"current_folder": bytestring(folder)}
    if names is not None:
        options["files"] = names
    before = sorted(os.listdir(chosen))
    code, request = ask("SaveFiles", options, token, answer)
    results = {"uris": [chosen.as_uri() + "/" + name for name in expected]} if expected else {}
    kept = sorted(os.listdir(chosen)) == before and writes_survive(last_results.get("uris", []))
    print(token, code, last_results == results, bool(request) == opened, kept)
    if last_results != results:
        print("  expected %r, got %r" % (results, last_results))


def names(*values):
    return GLib.Variant("aay", [value + b"\0" for value in values])


save_files("saveorder", names(b"new alpha.txt", "β.txt".encode(), b"raw-\xff?#%.txt"),
           ["new%20alpha.txt", "%CE%B2.txt", "raw-%FF%3F%23%25.txt"])

for taken in ("report.tar.zst", "report.tar copy.zst", ".hidden"):
    Path(guard(str(chosen / taken))).write_text("existing")
Path(guard(str(chosen / "photos"))).mkdir()
Path(guard(str(chosen / "dangling"))).symlink_to(guard(str(chosen / "missing-target")))
save_files("savecollisions", names(b"report.tar.zst", b"photos", b"dangling", b".hidden"),
           ["report.tar%20copy%202.zst", "photos%20copy", "dangling%20copy", ".hidden%20copy"])
save_files("saveduplicates", names(b"same.txt", b"same.txt", b"same copy.txt", b"same.txt"),
           ["same.txt", "same%20copy%202.txt", "same%20copy.txt", "same%20copy%203.txt"])
distinct = ("Report.txt", "report.txt", "letter.txt", "letter.txt.", "alpha.txt", "al\u00adpha.txt",
            "LongFilename.txt", "LONGFI~1.TXT", "unrelated.png")
save_files("savedistinct", names(*(name.encode() for name in distinct)), [quote(name) for name in distinct])
save_files("savefault", names(b"first", b"refused"), [])
long_name = b"x" * 246 + "é".encode() + b"tail.gz"
Path(guard(str(chosen / long_name.decode()))).touch()
save_files("savelong", names(long_name), ["x" * 246 + "%20copy.gz"])

for token, name in (("slash", b"dir/file"), ("absolute", b"/tmp/escape"), ("empty", b""),
                    ("dot", b"."), ("dotdot", b".."), ("nul", b"name\0tail"), ("long", b"x" * 256)):
    save_files("savebad" + token, names(b"valid", name), [], opened=False)
save_files("saveunterminated", GLib.Variant("aay", [b"no terminator"]), [], opened=False)
save_files("savebadtype", GLib.Variant("as", ["wrong type"]), [], opened=False)
save_files("savenonames", names(), [], opened=False)
save_files("savemissingnames", None, [], opened=False)
save_files("savecancel", names(b"cancelled"), [], {**folder_answer, "response": 1})


# Names on a file system that decides by itself which of them are one file, and the positions that need a copy name.
# None is a name it cannot store.
KEPT = ((b"file~1.txt", b"unrelated.png"), ())
CASE = ((b"Photo.JPG", b"photo.jpg", b"PHOTO COPY.jpg"), (1, 2))
DOT = ((b"letter.txt", b"letter.txt.", b"letter.txt."), (1, 2))
SPACE = ((b"first.txt", b"notes.txt "), None)
TAIL = ((b"LongFilename.txt", b"LONGFI~1.TXT"), (1,))
MOUNTS = {
    "casefold": (KEPT, CASE, (("Stra\u00dfe-\u00e9.txt", "STRASSE-e\u0301.txt"), (1,)),
                 (("alpha.txt", "al\u00adpha.txt"), (1,)), (("mango.txt", "mang\u200bo.txt"), (1,))),
    "exfat": (KEPT, CASE, DOT),
    "vfat": (KEPT, CASE, DOT, SPACE, ((b"notes.txt ",), None), TAIL, ((b"\xc9cole.txt", b"\xe9cole.txt"), (1,))),
    "nonumtail": (KEPT, CASE, DOT, SPACE, ((b"annual report.pdf", b"ANNUALRE.PDF"), (1,)),
                  ((b"LongFilename.txt", b"LONGFILE.TXT"), (1,))),
    "utf8": (KEPT, CASE, DOT, SPACE, TAIL, (("R\u00e9sum\u00e92026.pdf", "R\u00c9SUM\u00c9~1.PDF"), (1,)),
             (("\u00c9colePhoto.txt", "\u00c9COLEP~1.TXT"), (1,)),
             (("r\u00e9sum\u00e9 long.docx", "R\u00c9SUM\u00c9~1.DOC"), (1,)),
             (("\u00e9cole longue.txt", "\u00c9COLEL~1.TXT"), (1,)),
             (("\u00dcbersicht 2026.pdf", "\u00dcBERSI~1.PDF"), (1,)),
             (("gro\u00dfe Feier.txt", "GRO\u00dfEF~1.TXT"), (1,)),
             (("\u00e9t\u00e9 2024.txt", "\u00c9T\u00c9202~1.TXT"), (1,)),
             (("\u00f1and\u00fa \u00f1and\u00fa.pdf", "\u00d1AND\u00fa\u00d1~1.PDF"), (1,))),
}
for mount in os.environ["FLEA_PORTAL_MOUNTS"].split():
    good = True
    for index, (requested, renamed) in enumerate(MOUNTS[mount]):
        requested = [name.encode() if isinstance(name, str) else name for name in requested]
        target = Path(guard(os.path.join(fixture, "mount-" + mount, f"case {index}")))
        target.mkdir()
        code, _ = ask("SaveFiles", {"files": names(*requested)}, f"{mount}{index}",
                      {"response": 0, "uris": [target.as_uri()]})
        left = os.listdir(target)
        uris = last_results.get("uris", [])
        returned = [os.path.basename(unquote_to_bytes(urlsplit(uri).path)) for uri in uris]
        changed = tuple(at for at, (old, new) in enumerate(zip(requested, returned)) if old != new)
        answered = (code, changed) == ("0", renamed) if renamed is not None else (code, uris) == ("2", [])
        if not answered or left or not writes_survive(uris):
            good = False
            print("  expected %r to change %r on %s, got %s %r, left %r" % (requested, renamed, mount, code, returned, left))
    print("mount" + mount, good)

slow_folder = Path(guard(os.path.join(fixture, "slow"))).as_uri()
slow_names = [f"slow-{index}" for index in range(5)]
code, req = ask("SaveFiles", {"files": names(*(name.encode() for name in slow_names))}, "saveprogress",
                {"response": 0, "uris": [slow_folder]})
print("saveprogress", code, last_results == {"uris": [slow_folder + "/" + name for name in slow_names]})

# A shape that is neither bytes nor a list of them is refused rather than guessed at, so the picker
# opens where it would have anyway instead of somewhere the caller never named.
code, req = ask("OpenFile", {"current_folder": GLib.Variant("s", "/etc")}, "refused")
print("refused %s %s" % (code, said(req.get("folder", ""))))

filters = [("Same label", [(0, "*.png")]), ("Same label", [(1, "text/plain")])]
options = {"filters": GLib.Variant("a(sa(us))", filters), "current_filter": GLib.Variant("(sa(us))", filters[1])}
uri = "file://" + folder + "/name%20%23.txt"
code, req = ask("OpenFile", options, "filters", {"response": 0, "uris": [uri], "filter": 1})
print("filters %s %s %s %s" % (code, req.get("currentIndex"), last_results.get("uris") == [uri], last_results.get("current_filter") == filters[1]))
code, req = ask("OpenFile", options, "allfiles", {"response": 0, "uris": [uri], "filter": -1})
print("allfiles %s %s" % (code, last_results.get("current_filter") == ("All files", [(0, "*")])))
code, req = ask("OpenFile", options, "cancel", {"response": 1, "uris": [uri]})
print("cancel %s %s" % (code, last_results == {}))
for token, answer in [
    ("empty", {"response": 0, "uris": []}),
    ("badcode", {"response": True, "uris": [uri]}),
    ("missing", {}),
    ("badfilter", {"response": 0, "uris": [uri], "filter": 8}),
    ("remote", {"response": 0, "uris": ["file://remote/a"]}),
    ("nul", {"response": 0, "uris": ["file:///a%00b"]}),
    ("escape", {"response": 0, "uris": ["file:///a%xy"]}),
    ("rawspace", {"response": 0, "uris": ["file:///a b"]}),
]:
    code, req = ask("OpenFile", {}, token, answer)
    print("%s %s %s" % (token, code, last_results == {}))

os.rename(guard(os.path.join(fixture, "flea")), guard(os.path.join(fixture, "flea-away")))
try:
    code, req = ask("OpenFile", {}, "launcher")
    print("launcher %s %s" % (code, last_results == {}))
finally:
    os.rename(guard(os.path.join(fixture, "flea-away")), guard(os.path.join(fixture, "flea")))
os.rename(guard(os.path.join(fixture, "run")), guard(os.path.join(fixture, "run-away")))
try:
    code, req = ask("OpenFile", {}, "runtime")
    print("runtime %s %s" % (code, last_results == {}))
finally:
    os.rename(guard(os.path.join(fixture, "run-away")), guard(os.path.join(fixture, "run")))


# Hold the worker at its last name, with the earlier ones in its own folder, until the request has ended or `during` ran.
stalled = Path(guard(os.path.join(fixture, "stalled")))
entered = Path(guard(os.path.join(fixture, "gate", "entered")))
to_stalled = {"response": 0, "uris": [stalled.as_uri()]}


def listing():
    return {path.name: path.read_text() if path.is_file() else sorted(os.listdir(path)) for path in stalled.iterdir()}


def until(good, seconds):
    deadline = time.monotonic() + seconds
    while not good() and time.monotonic() < deadline:
        time.sleep(.01)
    return good()


def hold_worker(pool, token):
    entered.unlink(missing_ok=True)
    pending = pool.submit(ask, "SaveFiles", {"files": names(b"first", b"second", b"blocked")}, token, to_stalled, timeout=1700)
    until(lambda: entered.exists() or pending.done(), 1.2)
    return pending


def held_save(token, during=lambda: None, release=False, left={}):
    with open(guard(os.path.join(fixture, "gate", "lock")), "w") as lock, ThreadPoolExecutor() as pool:
        fcntl.flock(lock, fcntl.LOCK_EX)
        pending = hold_worker(pool, token)
        (own, held), = listing().items()
        hidden = own.startswith(".flea-save-") and held == ["first", "second"]
        during()
        if release:
            fcntl.flock(lock, fcntl.LOCK_UN)
        code, _ = pending.result()
        ended = bool(last_results) == release and not os.listdir(guard(os.path.join(fixture, "run")))
    until(lambda: sorted(os.listdir(stalled)) == sorted(left), 2)
    print(token, code, hidden, ended, listing() == left)


# Another program finishes files under two names that the worker already chose.
others = {"first": "a colleague's file", "second": ""}


def save_others():
    for name, text in others.items():
        Path(guard(str(stalled / name))).write_text(text)


def close_request(token):
    bus.call_sync(BACKEND, f"{OBJECT_PATH}/request/fleaportaltest/{token}", "org.freedesktop.impl.portal.Request",
                  "Close", None, None, Gio.DBusCallFlags.NONE, 1200, None)


def close_twice():
    save_others()
    close_request("closeworker")
    try:
        close_request("closeworker")
    except GLib.Error as error:
        print("closeagain", "org.freedesktop.DBus.Error.UnknownMethod" in error.message)


held_save("saveforeign", save_others, release=True, left=others)
for name in others:
    Path(guard(str(stalled / name))).unlink()
held_save("closeworker", close_twice, left=others)
for name in others:
    Path(guard(str(stalled / name))).unlink()
held_save("savestall")

# Four workers that outlive their requests stop new SaveFiles calls, and only those, until they have ended.
with open(guard(os.path.join(fixture, "gate", "lock")), "w") as lock, ThreadPoolExecutor() as pool:
    fcntl.flock(lock, fcntl.LOCK_EX)
    codes = []
    for index in range(4):
        pending = hold_worker(pool, f"limit{index}")
        close_request(f"limit{index}")
        codes.append(pending.result()[0])
    refused, opened = ask("SaveFiles", {"files": names(b"one")}, "limitrefused", folder_answer)
    other, _ = ask("OpenFile", {}, "limitopen", folder_answer)
    waiting = len(os.listdir(stalled))
print("limit", *codes, refused, opened, other, waiting)
print("limitends", until(lambda: ask("SaveFiles", {"files": names(b"one")}, "limitends", folder_answer)[0] == "0", 2),
      until(lambda: not os.listdir(stalled), 2))
held_save("termworker", lambda: os.kill(int(os.environ["FLEA_PORTAL_PID"]), signal.SIGTERM))
print("termname", owns_the_name())
