"""The Icons example's sets and custom themes: folder names, variants, folders, recolored accents and bounds."""
import contextlib
import errno
import json
import os
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
import unicodedata
import unittest
from unittest import mock
from xml.etree import ElementTree
import zlib

ROOT = pathlib.Path(__file__).resolve().parents[1]
FOLDER = ROOT / "examples/plugins/file-icons"
sys.dont_write_bytecode = True
sys.path.insert(0, str(FOLDER))
import desktop  # noqa: E402
import iconsets  # noqa: E402
import papercraft  # noqa: E402
import plugin  # noqa: E402
import tint  # noqa: E402

SVG = (
    '<svg xmlns="http://www.w3.org/2000/svg"><defs><linearGradient id="abc">'
    '<stop style="stop-color:#5294e2"/></linearGradient></defs>'
    '<path fill="#5294E2" d="M0 0h4v4z"/><path fill="url(#abc)"/>'
    '<path style="fill:#ffffff;stroke:#4877b1cc"/><use href="#bad"/></svg>'
)


@contextlib.contextmanager
def sandbox():
    root = pathlib.Path(tempfile.mkdtemp(prefix="flea-file-icons-", dir="/tmp"))
    marker = root / ".flea-test-sandbox"
    marker.write_text("file-icons fixture\n")
    try:
        yield root
    finally:
        if (root.is_absolute() and root.parent == pathlib.Path("/tmp")
                and root.name.startswith("flea-file-icons-") and marker.is_file()):
            shutil.rmtree(root)
        else:
            raise RuntimeError("refused unmarked file-icons cleanup")


def theme(root, name, inherits="hicolor", files=(), folder="64x64/mimetypes", size=64, base=None):
    path = (base or root / "data/icons") / name
    (path / folder).mkdir(parents=True, exist_ok=True)
    (path / "index.theme").write_text(
        f"[Icon Theme]\nName={name}\nInherits={inherits}\nDirectories={folder},16x16/mimetypes\n\n"
        f"[{folder}]\nSize={size}\nContext=MimeTypes\nType=Fixed\n\n"
        "[16x16/mimetypes]\nSize=16\nContext=MimeTypes\nType=Fixed\n"
    )
    for icon in files:
        (path / folder / icon).write_text(SVG)
    return path


def environment(root, **extra):
    return {
        "PATH": "/usr/bin:/bin",
        "HOME": str(root / "home"),
        "XDG_DATA_HOME": str(root / "data"),
        "XDG_DATA_DIRS": str(root / "none"),
        "XDG_CACHE_HOME": str(root / "cache"),
        "XDG_CONFIG_HOME": str(root / "config"),
        "XDG_STATE_HOME": str(root / "state"),
        "OMARCHY_PATH": str(root / "omarchy"),
    } | extra


def answer(root, settings, **extra):
    """One file-icons answer computed in this process, under the sandbox's environment."""
    with mock.patch.dict(os.environ, environment(root, **extra), clear=True):
        return plugin.file_icons(plugin.read_settings(settings))


def owned(path, stamp):
    """A configuration folder as the plugin makes it, with its marker, last used at the given time."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.parent.chmod(0o700)
    path.mkdir(mode=0o700)
    (path / tint.MARKER).write_bytes(tint.MARKER_TEXT)
    os.utime(path, (stamp, stamp))
    return path


def temp_name(pid, n):
    """A temporary file name in the exact form the plugin writes."""
    return f".tmp-{pid}-{n:016x}.svg"


def run(root, *settings, **extra):
    env = environment(root, **extra)
    messages = [{"op": "hello", "protocolVersion": 1}]
    for item in settings:
        messages += [{"op": "settings", "settings": item}, {"op": "file-icons"}]
    result = subprocess.run(
        [str(FOLDER / "plugin.py")], input="\n".join(map(json.dumps, messages)) + "\n",
        capture_output=True, text=True, timeout=20, check=True, env=env,
    )
    lines = result.stdout.splitlines()
    for line in lines:
        assert len((line + "\n").encode("utf-8")) <= 65536, "one answer stays within maxMessageBytes"
    return [json.loads(line)["icons"] for line in lines[2::2]]


class FolderNames(unittest.TestCase):
    def first(self, preset, color, variant):
        return iconsets.candidates(preset, color, variant)[0]

    def test_each_set_names_its_real_upstream_folders(self):
        self.assertEqual(self.first("papirus", "default", "dark"), ("Papirus-Dark", True))
        self.assertEqual(self.first("tela", "purple", "dark"), ("Tela-purple-dark", True))
        self.assertEqual(self.first("tela", "teal", "auto"), ("Tela-manjaro", True))
        self.assertEqual(self.first("colloid", "nord", "dark"), ("Colloid-Nord-Dark", True))
        self.assertEqual(self.first("colloid", "blue", "light"), ("Colloid-Light", True))
        self.assertEqual(self.first("whitesur", "green", "dark"), ("WhiteSur-green-dark", True))
        self.assertEqual(self.first("yaru", "green", "dark"), ("Yaru-sage-dark", True))
        self.assertEqual(self.first("yaru", "cyan", "dark"), ("Yaru-prussiangreen-dark", True))
        self.assertEqual(self.first("nordzy", "cyan", "dark"), ("Nordzy-cyan-dark", True))
        self.assertEqual(self.first("nordzy", "teal", "auto"), ("Nordzy-turquoise", True))
        self.assertEqual(self.first("breeze", "default", "dark"), ("breeze-dark", True))
        self.assertEqual(self.first("kora", "grey", "light"), ("kora-pgrey", True))
        self.assertEqual(self.first("gruvbox-plus", "default", "light"), ("Gruvbox-Plus-Dark", True))
        # A color the set has no folder for falls to its plain folders, marked for recoloring.
        self.assertEqual(iconsets.candidates("papirus", "green", "dark"), [("Papirus-Dark", False), ("Papirus", False)])
        self.assertEqual(iconsets.candidates("tela", "cyan", "light"), [("Tela-light", False), ("Tela", False)])

    def test_the_manifest_offers_exactly_the_plugins_sets_and_colors(self):
        manifest = json.loads((FOLDER / "manifest.json").read_text())
        fields = {field["key"]: field for field in manifest["schema"]}
        presets = [o["value"] for o in fields["preset"]["options"]]
        self.assertEqual(presets[:3], ["auto", "desktop-apps", "papercraft"])
        self.assertEqual(sorted(presets), sorted(["auto", "desktop-apps"] + list(iconsets.PRESETS)))
        self.assertEqual(len(presets), 13)
        # After Automatic, App icons and Omarchy's own set, the menu lists the sets A to Z by label.
        labels = [o["label"] for o in fields["preset"]["options"]]
        self.assertEqual(labels[:3], ["Automatic", "App icons", "Papercraft"])
        self.assertEqual(labels[3:], sorted(labels[3:], key=str.lower))
        swatches = {o["value"]: o.get("swatch") for o in fields["color"]["options"]}
        self.assertEqual(swatches, {"default": None} | iconsets.COLORS)
        self.assertEqual([o["value"] for o in fields["variant"]["options"]], list(iconsets.VARIANTS))
        for field in fields.values():
            self.assertLessEqual(len(field.get("options", [])), 16)
        for colors in (spec["colors"] for spec in iconsets.PRESETS.values()):
            self.assertLessEqual(set(colors), set(iconsets.COLORS))


class Answers(unittest.TestCase):
    def test_a_native_color_folder_wins_and_variants_follow_inherits(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg", "image-x-generic.svg", "text-x-generic-symbolic.svg"])
            theme(root, "Papirus-Dark", inherits="Papirus")
            theme(root, "Tela-purple-dark", files=["text-x-python.svg"])
            dark, tela = run(root, {"preset": "papirus", "variant": "dark"},
                             {"preset": "tela", "color": "purple", "variant": "dark"})
            self.assertEqual(list(dark), ["image/*", "text/x-python"], "wildcards first, symbolic icons skipped")
            self.assertTrue(dark["text/x-python"].endswith("/icons/Papirus/64x64/mimetypes/text-x-python.svg"))
            self.assertTrue(tela["text/x-python"].endswith("/icons/Tela-purple-dark/64x64/mimetypes/text-x-python.svg"))
            self.assertFalse((root / "cache/flea").exists(), "native folders write no cache")

    def test_a_missing_color_is_recolored_into_the_bounded_cache(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            (icons,) = run(root, {"preset": "papirus", "color": "green", "variant": "dark"})
            cache = root / "cache/flea/file-icons/papirus-green-dark"
            made = pathlib.Path(icons["text/x-python"])
            self.assertEqual(made.parent, cache)
            self.assertRegex(made.name, r"^text-x-python-[0-9a-f]{16}\.svg$", "the name carries the source identity")
            text = made.read_text()
            self.assertNotIn("5294", text.lower())
            self.assertIn('fill="url(#abc)"', text)
            self.assertIn('href="#bad"', text)
            self.assertIn("fill:#ffffff", text)
            self.assertRegex(text, r"stroke:#[0-9a-f]{6}cc", "alpha digits are kept")
            self.assertEqual(sorted(p.name for p in cache.iterdir()), [tint.MARKER, made.name])
            self.assertEqual(cache.stat().st_mode & 0o777, 0o700)
            self.assertEqual(made.stat().st_mode & 0o777, 0o600)

    def test_a_set_that_is_not_installed_falls_back_to_automatic(self):
        with sandbox() as root:
            (icons,) = run(root, {"preset": "whitesur", "color": "red", "variant": "light"})
            self.assertEqual(icons, iconsets.AUTO_ICONS)
            self.assertFalse((root / "cache").exists())

    def test_unknown_values_fall_back_and_folder_names_match_in_any_case(self):
        with sandbox() as root:
            theme(root, "tela-PURPLE-DARK", files=["text-x-python.svg"])
            native, junk = run(root, {"preset": "tela", "color": "purple", "variant": "dark"},
                               {"preset": "../x", "color": "#fff", "variant": 3, "useDesktopApps": "no"})
            self.assertTrue(native["text/x-python"].endswith("/tela-PURPLE-DARK/64x64/mimetypes/text-x-python.svg"))
            self.assertEqual(junk, iconsets.AUTO_ICONS)

    def test_a_large_set_stays_within_one_message_with_wildcards_kept(self):
        with sandbox() as root:
            names = [f"application-x-vendor-format-{n:04d}-with-a-long-name.svg" for n in range(1500)]
            theme(root, "Adwaita", files=names + ["video-x-generic.svg", "text-x-generic.svg"])
            (icons,) = run(root, {"preset": "adwaita"})
            self.assertGreater(len(icons), 200)
            self.assertLess(len(icons), 1024)
            self.assertEqual(list(icons)[:2], ["text/*", "video/*"])


class CacheSafety(unittest.TestCase):
    def test_only_the_plugins_own_folders_are_pruned_and_live_writes_survive(self):
        with sandbox() as root:
            base = root / "cache/flea/file-icons"
            for n in range(6):
                owned(base / f"tela-red-dark{n}", n + 10)
            (base / "keep.me").mkdir()
            (base / "notes").mkdir()
            (base / "notes/fixture.txt").write_text("not the plugin's\n")
            os.utime(base / "notes", (1, 1))
            # Another plugin process is still writing in the oldest folder and in the one in use.
            busy = owned(base / "papirus-green-dark", 0)
            (busy / temp_name(77, 1)).write_text("<svg/>")
            stale = busy / temp_name(66, 2)
            stale.write_text("<svg/>")
            os.utime(stale, (time.time() - 600,) * 2)
            (base / "tela-red-dark0" / temp_name(88, 3)).write_text("<svg/>")
            os.utime(base / "tela-red-dark0", (10, 10))
            with tint.Cache("papirus-green-dark", root / "cache") as cache:
                self.assertTrue(cache.prepare())
                for bad in ("../x", ".hidden", "a/b", "", "x" * 300):
                    self.assertIsNone(cache.write(str(root / "missing.svg"), bad, "#e62d42"), bad)
            kept = sorted(p.name for p in base.iterdir())
            self.assertEqual(kept, ["keep.me", "notes", "papirus-green-dark", "tela-red-dark0",
                                    "tela-red-dark3", "tela-red-dark4", "tela-red-dark5"])
            self.assertEqual((base / "notes/fixture.txt").read_text(), "not the plugin's\n")
            self.assertTrue((busy / temp_name(77, 1)).exists(), "a live write in the folder in use is kept")
            self.assertFalse(stale.exists(), "a temporary file older than a minute is swept")
            self.assertTrue((base / "tela-red-dark0" / temp_name(88, 3)).exists(), "a folder being written is kept")
            with self.assertRaises(ValueError):
                tint.Cache("../escape", root / "cache")

    def test_two_writers_on_one_configuration_both_answer(self):
        with sandbox() as root:
            source = root / "a.svg"
            source.write_text(SVG)
            results, ready = [], threading.Barrier(4)

            def writer():
                with tint.Cache("papirus-green-dark", root / "cache") as cache:
                    ready.wait()
                    results.append(cache.prepare() and cache.write(str(source), "text-x-python", "#3a944a"))

            threads = [threading.Thread(target=writer) for _ in range(4)]
            for thread in threads:
                thread.start()
            for thread in threads:
                thread.join(10)
            self.assertEqual(len(set(results)), 1, results)
            self.assertTrue(pathlib.Path(results[0]).read_text().startswith("<svg"))

    def test_a_failed_temporary_file_keeps_the_source_icon(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            full = OSError(errno.ENOSPC, "No space left on device")
            with mock.patch.object(tint, "_new_temp", side_effect=full):
                icons = answer(root, {"preset": "papirus", "color": "green"})
            self.assertTrue(icons["text/x-python"].endswith("/icons/Papirus/64x64/mimetypes/text-x-python.svg"))
            cache = root / "cache/flea/file-icons/papirus-green-auto"
            self.assertEqual([p.name for p in cache.iterdir()], [tint.MARKER])

    def test_a_relative_or_empty_cache_home_falls_back_to_home_cache(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            for value in ("relcache", ""):
                (icons,) = run(root, {"preset": "papirus", "color": "red"}, XDG_CACHE_HOME=value)
                path = icons["text/x-python"]
                self.assertTrue(path.startswith(str(root / "home/.cache/flea/file-icons/papirus-red-auto/")), path)
            self.assertFalse((FOLDER / "relcache").exists())

    def test_a_folder_stays_within_its_file_bound(self):
        with sandbox() as root:
            theme(root, "Papirus", files=[f"text-x-type{n}.svg" for n in range(6)])
            cache = root / "cache/flea/file-icons/papirus-green-auto"
            owned(cache, 1)
            for n in range(5):
                old = cache / f"text-x-gone{n}-{n:016x}.svg"
                old.write_text("<svg/>")
                os.utime(old, (n + 1,) * 2)
            with mock.patch.object(tint, "MAX_FILES", 8):
                icons = answer(root, {"preset": "papirus", "color": "green"})
            kept = [p.name for p in cache.iterdir() if p.name.endswith(".svg")]
            self.assertEqual(len(kept), 8)
            self.assertTrue(all(pathlib.Path(p).name in kept for p in icons.values()), "icons in use are kept")
            self.assertNotIn("text-x-gone1-0000000000000001.svg", kept, "the least recent go first")

    def test_a_symlinked_cache_is_refused_and_icons_keep_their_source(self):
        with sandbox() as root:
            elsewhere = root / "elsewhere"
            elsewhere.mkdir()
            (root / "cache/flea").mkdir(parents=True)
            (root / "cache/flea/file-icons").symlink_to(elsewhere)
            theme(root, "breeze", files=["text-x-python.svg"])
            (icons,) = run(root, {"preset": "breeze", "color": "red"})
            self.assertTrue(icons["text/x-python"].endswith("/icons/breeze/64x64/mimetypes/text-x-python.svg"))
            self.assertEqual(list(elsewhere.iterdir()), [])

    def test_recolor_keeps_greys_and_moves_hue(self):
        self.assertIsNone(tint.shift("808080", "#e62d42"))
        self.assertIsNone(tint.shift("fff", "#e62d42"))
        moved = tint.shift("5294e2", "#e62d42")
        r, g, b = (int(moved[i:i + 2], 16) for i in (0, 2, 4))
        self.assertGreater(r, g)
        self.assertGreater(r, b)


class Discovery(unittest.TestCase):
    def test_the_scan_limit_returns_paths_on_both_sides_with_and_without_recolor(self):
        with sandbox() as root:
            theme(root, "Papirus", files=[f"text-x-type{n:02d}.svg" for n in range(12)])
            for limit in (11, 12, 13, 24, 25):
                for color in ("default", "green"):
                    with mock.patch.object(iconsets, "MAX_SCANNED", limit):
                        icons = answer(root, {"preset": "papirus", "color": color})
                    self.assertGreater(len(icons), 0, (limit, color))
                    self.assertTrue(all(isinstance(v, str) and v.endswith(".svg") for v in icons.values()),
                                    (limit, color, icons))
                    self.assertLessEqual(len(icons), min(limit, 12), (limit, color))

    def test_link_loops_and_unreadable_entries_are_skipped_one_by_one(self):
        with sandbox() as root:
            path = theme(root, "Papirus", files=["text-x-python.svg"])
            icons_root = path.parent
            (icons_root / "Loop").symlink_to(icons_root / "Loop")
            (icons_root / "Ring").symlink_to(icons_root / "Ring2")
            (icons_root / "Ring2").symlink_to(icons_root / "Ring")
            (path / "64x64/mimetypes/text-x-c.svg").symlink_to(path / "64x64/mimetypes/text-x-c.svg")
            (icons,) = run(root, {"preset": "papirus", "color": "green"})
            self.assertIn("text/x-python", icons)
            self.assertNotIn("text/x-c", icons)

    def test_a_fifo_never_blocks_and_never_shadows_an_inherited_icon(self):
        with sandbox() as root:
            theme(root, "hicolor", inherits="", files=["text-x-python.svg"])
            top = theme(root, "Papirus")
            os.mkfifo(top / "64x64/mimetypes/text-x-python.svg")
            started = time.monotonic()
            (icons,) = run(root, {"preset": "papirus", "color": "green"})
            self.assertLess(time.monotonic() - started, 10)
            self.assertIn("/papirus-green-auto/text-x-python-", icons["text/x-python"])
            with tint.Cache("papirus-red-auto", root / "cache") as cache:
                self.assertTrue(cache.prepare())
                self.assertIsNone(cache.write(str(top / "64x64/mimetypes/text-x-python.svg"), "text-x-python", "#e62d42"))
            self.assertIsNone(tint.open_regular(str(top), 10), "a folder is not read")

    def test_theme_folders_and_links_stay_inside_the_icon_roots(self):
        with sandbox() as root:
            theme(root, "hicolor", inherits="", files=["text-x-python.svg", "text-x-c.svg"])
            top = theme(root, "Papirus")
            secret = root / "home/secret.svg"
            secret.parent.mkdir(parents=True)
            secret.write_text(SVG)
            (top / "64x64/mimetypes/text-x-python.svg").symlink_to(secret)
            (top / "64x64/mimetypes/text-x-c.svg").symlink_to(top / "missing.svg")
            outside = root / "home/outside"
            outside.mkdir()
            (outside / "text-x-rust.svg").write_text(SVG)
            index = top / "index.theme"
            index.write_text(index.read_text().replace("Directories=", f"Directories={outside},../../../home/outside,")
                             + f"\n[{outside}]\nSize=96\nContext=MimeTypes\nType=Fixed\n"
                             + "\n[../../../home/outside]\nSize=96\nContext=MimeTypes\nType=Fixed\n")
            (icons,) = run(root, {"preset": "papirus"})
            self.assertTrue(icons["text/x-python"].endswith("/icons/hicolor/64x64/mimetypes/text-x-python.svg"))
            self.assertTrue(icons["text/x-c"].endswith("/icons/hicolor/64x64/mimetypes/text-x-c.svg"))
            self.assertNotIn("text/x-rust", icons)

    def test_a_theme_folder_linked_into_an_icon_root_still_answers(self):
        with sandbox() as root:
            real = theme(root, "Papirus", files=["text-x-python.svg"])
            moved = root / "opt/Papirus"
            moved.parent.mkdir()
            real.rename(moved)
            real.symlink_to(moved)
            (icons,) = run(root, {"preset": "papirus"})
            self.assertTrue(icons["text/x-python"].endswith("/icons/Papirus/64x64/mimetypes/text-x-python.svg"))

    def test_automatic_follows_flea_theme_order(self):
        with sandbox() as root:
            config = root / "config"
            (config / "gtk-3.0").mkdir(parents=True)
            (config / "gtk-3.0/settings.ini").write_text("[Settings]\ngtk-icon-theme-name=Gtk3\n")
            (config / "gtk-4.0").mkdir(parents=True)
            (config / "gtk-4.0/settings.ini").write_text("[Settings]\ngtk-icon-theme-name=Gtk4\n")
            state = root / "home/.local/state/omarchy/current/theme"
            env = environment(root)
            with mock.patch.dict(os.environ, env, clear=True):
                self.assertEqual(desktop.desktop_icon_theme(), "Gtk3")
                state.mkdir(parents=True)
                (state / "icons.theme").write_text("Yaru-blue\n")
                self.assertEqual(desktop.desktop_icon_theme(), "Yaru-blue")
            with mock.patch.dict(os.environ, env | {"QS_ICON_THEME": "Papirus"}, clear=True):
                self.assertEqual(desktop.desktop_icon_theme(), "Papirus")


class Recolor(unittest.TestCase):
    def test_long_whitespace_before_a_value_that_is_not_hex_is_linear(self):
        for text in ('<rect style="fill:' + " " * 16000 + 'none"/>', '<rect fill="' + " " * 16000 + 'x"/>'):
            started = time.perf_counter()
            self.assertEqual(tint.recolor(text, "#e62d42"), text)
            self.assertLess(time.perf_counter() - started, 0.02)
        whole = '<rect style="fill:' + " " * (tint.MAX_SVG_BYTES - 30) + 'none"/>'
        started = time.perf_counter()
        tint.recolor(whole, "#e62d42")
        self.assertLess(time.perf_counter() - started, 0.25)

    def test_an_answer_that_grows_past_the_cap_keeps_its_source(self):
        with sandbox() as root:
            body = '<path fill="#59e"/>' * ((tint.MAX_SVG_BYTES - 20) // 19)
            source = root / "grow.svg"
            source.write_text(f"<svg>{body}</svg>")
            self.assertLessEqual(source.stat().st_size, tint.MAX_SVG_BYTES)
            self.assertGreater(len(tint.recolor(source.read_text(), "#e62d42")), tint.MAX_SVG_BYTES)
            with tint.Cache("papirus-red-auto", root / "cache") as cache:
                self.assertTrue(cache.prepare())
                self.assertIsNone(cache.write(str(source), "text-x-grow", "#e62d42"))


class Invalidation(unittest.TestCase):
    def test_switching_the_desktop_theme_never_serves_the_old_artwork(self):
        with sandbox() as root:
            first = theme(root, "ThemeA", files=["text-x-python.svg"])
            second = theme(root, "ThemeB", files=["text-x-python.svg"])
            (first / "64x64/mimetypes/text-x-python.svg").write_text('<svg><path fill="#5294e2"/>A</svg>')
            (second / "64x64/mimetypes/text-x-python.svg").write_text('<svg><path fill="#5294e2"/>B</svg>')
            os.utime(second / "64x64/mimetypes/text-x-python.svg", (1, 1))
            settings = root / "config/gtk-3.0/settings.ini"
            settings.parent.mkdir(parents=True)
            answers = []
            for name in ("ThemeA", "ThemeB"):
                settings.write_text(f"[Settings]\ngtk-icon-theme-name={name}\n")
                (icons,) = run(root, {"preset": "auto", "color": "purple"})
                answers.append(icons["text/x-python"])
            self.assertNotEqual(answers[0], answers[1])
            self.assertTrue(pathlib.Path(answers[0]).read_text().endswith("A</svg>"))
            self.assertTrue(pathlib.Path(answers[1]).read_text().endswith("B</svg>"))

    def test_an_older_dark_variant_installed_later_replaces_the_plain_one(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            (before,) = run(root, {"preset": "papirus", "color": "green", "variant": "dark"})
            dark = theme(root, "Papirus-Dark", files=["text-x-python.svg"])
            icon = dark / "64x64/mimetypes/text-x-python.svg"
            icon.write_text('<svg><path fill="#5294e2"/>dark</svg>')
            os.utime(icon, (1, 1))
            (after,) = run(root, {"preset": "papirus", "color": "green", "variant": "dark"})
            self.assertNotEqual(before["text/x-python"], after["text/x-python"])
            self.assertTrue(pathlib.Path(after["text/x-python"]).read_text().endswith("dark</svg>"))



def places(path, files, folder="64x64/places", size=64):
    """Adds a Places folder holding the given folder icons to a theme made by theme()."""
    (path / folder).mkdir(parents=True, exist_ok=True)
    index = path / "index.theme"
    text = index.read_text().replace("Directories=", f"Directories={folder},", 1)
    index.write_text(text + f"\n[{folder}]\nSize={size}\nContext=Places\nType=Fixed\n")
    for icon in files:
        (path / folder / icon).write_text(SVG)
    return path / folder


class Ownership(unittest.TestCase):
    def test_an_unmarked_folder_is_never_adopted_and_keeps_every_file(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            slug = root / "cache/flea/file-icons/papirus-red-auto"
            slug.mkdir(parents=True, mode=0o700)
            for name in ("fixture.txt", ".tmp-notes.txt", temp_name(5, 6)):
                (slug / name).write_text("keep\n")
                os.utime(slug / name, (1, 1))
            (icons,) = run(root, {"preset": "papirus", "color": "red"})
            self.assertTrue(icons["text/x-python"].endswith("/icons/Papirus/64x64/mimetypes/text-x-python.svg"))
            self.assertEqual(sorted(p.name for p in slug.iterdir()), sorted(["fixture.txt", ".tmp-notes.txt", temp_name(5, 6)]))

    def test_only_the_plugins_own_temporary_names_are_swept(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            base = root / "cache/flea/file-icons"
            active = owned(base / "papirus-red-auto", 5)
            foreign = [".tmp-notes.txt", ".tmp-1-old.svg", ".tmp-x-0000000000000000.svg", "notes.txt"]
            for name in foreign + [temp_name(9, 9)]:
                (active / name).write_text("x")
                os.utime(active / name, (1, 1))
            for n in range(5):
                old = owned(base / f"tela-red-dark{n}", n + 1)
                (old / ".tmp-notes.txt").write_text("x")
                (old / f"text-x-c-{n:016x}.svg").write_text("<svg/>")
                os.utime(old / ".tmp-notes.txt", (1, 1))
                os.utime(old, (n + 1, n + 1))
            (icons,) = run(root, {"preset": "papirus", "color": "red"})
            self.assertIn("/papirus-red-auto/text-x-python-", icons["text/x-python"])
            for name in foreign:
                self.assertTrue((active / name).exists(), name)
            self.assertFalse((active / temp_name(9, 9)).exists(), "the plugin's own stale temporary file goes")
            for n in range(2):
                old = base / f"tela-red-dark{n}"
                self.assertEqual(sorted(p.name for p in old.iterdir()), sorted([".tmp-notes.txt", tint.MARKER]), n)

    def test_a_marker_that_is_a_fifo_or_wrong_never_blocks_and_keeps_the_source(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            base = root / "cache/flea/file-icons"
            fifo = base / "papirus-red-auto"
            fifo.mkdir(parents=True, mode=0o700)
            base.chmod(0o700)
            os.mkfifo(fifo / tint.MARKER)
            wrong = owned(base / "papirus-green-auto", 5)
            (wrong / tint.MARKER).write_text("")
            started = time.monotonic()
            red, green = run(root, {"preset": "papirus", "color": "red"}, {"preset": "papirus", "color": "green"})
            self.assertLess(time.monotonic() - started, 10)
            for icons in (red, green):
                self.assertTrue(icons["text/x-python"].endswith("/icons/Papirus/64x64/mimetypes/text-x-python.svg"))
            self.assertTrue(stat_fifo(fifo / tint.MARKER))
            self.assertEqual(sorted(p.name for p in wrong.iterdir()), [tint.MARKER])


def stat_fifo(path):
    import stat as stat_module
    return stat_module.S_ISFIFO(os.lstat(path).st_mode)


class Admission(unittest.TestCase):
    def check(self, root, cache, icons):
        names = [pathlib.Path(p) for p in icons.values()]
        for path in names:
            self.assertTrue(path.exists(), path)
        files = [p for p in cache.iterdir() if tint.CACHED_RE.fullmatch(p.name)]
        self.assertLessEqual(len(files), tint.MAX_FILES)
        self.assertLessEqual(sum(p.stat().st_size for p in files), tint.MAX_BYTES)
        return sum(1 for p in names if p.parent == cache)

    def test_every_returned_icon_exists_after_trim_under_both_caps(self):
        with sandbox() as root:
            path = theme(root, "Papirus", files=[f"text-x-t{n:02d}.svg" for n in range(20)])
            for n in range(20):
                (path / f"64x64/mimetypes/text-x-t{n:02d}.svg").write_text(SVG + " " * 700)
            cache = root / "cache/flea/file-icons/papirus-green-auto"
            for caps in ({"MAX_BYTES": 6000}, {"MAX_FILES": 4}, {"MAX_BYTES": 6000, "MAX_FILES": 3}):
                with contextlib.ExitStack() as stack:
                    for key, value in caps.items():
                        stack.enter_context(mock.patch.object(tint, key, value))
                    owned(cache, 1) if not cache.exists() else None
                    for n in range(6):
                        (cache / f"text-x-old{n}-{n:016x}.svg").write_text("<svg/>" * 200)
                    counts = []
                    for _ in range(2):
                        icons = answer(root, {"preset": "papirus", "color": "green"})
                        self.assertEqual(len(icons), 20, caps)
                        counts.append(self.check(root, cache, icons))
                    self.assertGreater(counts[0], 0, caps)
                    self.assertLess(counts[0], 20, caps)
                    self.assertEqual(counts[0], counts[1], caps)


class Folders(unittest.TestCase):
    def test_the_folder_comes_first_and_automatic_names_it(self):
        self.assertEqual(next(iter(iconsets.AUTO_ICONS.items())), ("inode/directory", "folder"))
        with sandbox() as root:
            names = [f"application-x-vendor-format-{n:04d}-with-a-long-name.svg" for n in range(1500)]
            path = theme(root, "Adwaita", files=names)
            places(path, ["folder.svg", "user-home.svg"])
            (icons,) = run(root, {"preset": "adwaita"})
            self.assertEqual(next(iter(icons)), "inode/directory", "a full answer never crowds the folder out")
            self.assertTrue(icons["inode/directory"].endswith("/icons/Adwaita/64x64/places/folder.svg"))

    def test_a_set_with_its_own_colored_folder_uses_it(self):
        with sandbox() as root:
            path = theme(root, "Papirus", files=["text-x-python.svg"])
            places(path, ["folder.svg", "folder-red.svg", "folder-violet.svg"])
            red, purple, plain = run(root, {"preset": "papirus", "color": "red"}, {"preset": "papirus", "color": "purple"},
                                     {"preset": "papirus"})
            self.assertTrue(red["inode/directory"].endswith("/64x64/places/folder-red.svg"))
            self.assertTrue(purple["inode/directory"].endswith("/64x64/places/folder-violet.svg"))
            self.assertTrue(plain["inode/directory"].endswith("/64x64/places/folder.svg"))
            self.assertIn("/papirus-red-auto/text-x-python-", red["text/x-python"])

    def test_a_plain_folder_is_recolored_when_no_colored_one_ships(self):
        with sandbox() as root:
            places(theme(root, "Breeze", files=["text-x-python.svg"]), ["folder.svg"])
            (icons,) = run(root, {"preset": "breeze", "color": "green"})
            made = pathlib.Path(icons["inode/directory"])
            self.assertEqual(made.parent, root / "cache/flea/file-icons/breeze-green-auto")
            self.assertRegex(made.name, r"^folder-[0-9a-f]{16}\.svg$")
            self.assertNotIn("5294", made.read_text().lower())

    def test_desktop_apps_never_give_a_folder_an_app_icon(self):
        with sandbox() as root:
            apps = root / "data/applications"
            apps.mkdir(parents=True)
            (apps / "files.desktop").write_text("[Desktop Entry]\nIcon=org.example.Files\n")
            (root / "config").mkdir()
            (root / "config/mimeapps.list").write_text("[Default Applications]\ninode/directory=files.desktop;\n")
            apps_only, mixed = run(root, {"preset": "desktop-apps"}, {"useDesktopApps": True})
            self.assertEqual(apps_only, {})
            self.assertEqual(mixed["inode/directory"], "folder")


class ThemeOrder(unittest.TestCase):
    def test_automatic_matches_flea_order_and_ends_at_hicolor(self):
        with sandbox() as root:
            config = root / "config"
            omarchy = config / "omarchy/current/theme"
            omarchy.mkdir(parents=True)
            (omarchy / "icons.theme").write_text("Config\n")
            gtk3 = config / "gtk-3.0/settings.ini"
            gtk3.parent.mkdir(parents=True)
            with mock.patch.dict(os.environ, environment(root) | {"QS_ICON_THEME": "  "}, clear=True):
                self.assertEqual(desktop.desktop_icon_theme(), "hicolor")
                gtk3.write_text("[Settings]\ngtk-icon-theme-name=Gtk3\n")
                self.assertEqual(desktop.desktop_icon_theme(), "Gtk3", "Flea never reads ~/.config/omarchy")
                gtk3.write_text("[Settings]\ngtk-icon-theme-name=My Icons \n")
                self.assertEqual(desktop.desktop_icon_theme(), "My Icons")
                gtk3.write_text("[Settings]\ngtk-icon-theme-name=../x\n")
                self.assertEqual(desktop.desktop_icon_theme(), "hicolor")

    def test_automatic_with_an_accent_falls_back_to_hicolor(self):
        with sandbox() as root:
            theme(root, "hicolor", inherits="", files=["text-x-python.svg"])
            (icons,) = run(root, {"preset": "auto", "color": "red"}, QS_ICON_THEME="Missing Theme")
            self.assertIn("/auto-red-auto/text-x-python-", icons["text/x-python"])


class CustomTheme(unittest.TestCase):
    def test_a_custom_theme_overrides_the_set_with_its_variant_and_accent(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            plain = theme(root, "Qogir", files=["text-x-python.svg"])
            places(plain, ["folder.svg"])
            dark = theme(root, "Qogir-Dark", inherits="Qogir", files=["text-x-python.svg"])
            (dark / "64x64/mimetypes/text-x-python.svg").write_text('<svg><path fill="#5294e2"/>dark</svg>')
            asked = {"preset": "papirus", "customTheme": " qogir "}
            native, darker, light, red = run(root, asked, asked | {"variant": "dark"}, asked | {"variant": "light"},
                                             asked | {"variant": "dark", "color": "red"})
            self.assertTrue(native["text/x-python"].endswith("/icons/Qogir/64x64/mimetypes/text-x-python.svg"))
            self.assertTrue(native["inode/directory"].endswith("/icons/Qogir/64x64/places/folder.svg"))
            self.assertTrue(darker["text/x-python"].endswith("/icons/Qogir-Dark/64x64/mimetypes/text-x-python.svg"))
            self.assertTrue(light["text/x-python"].endswith("/icons/Qogir/64x64/mimetypes/text-x-python.svg"))
            made = pathlib.Path(red["text/x-python"])
            self.assertRegex(made.parent.name, r"^custom-[0-9a-f]{12}-red-dark$")
            self.assertTrue(made.read_text().endswith("dark</svg>"))
            self.assertNotIn("5294", made.read_text().lower())
            self.assertEqual(pathlib.Path(red["inode/directory"]).parent, made.parent)

    def test_a_missing_custom_theme_keeps_the_set_then_automatic(self):
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            kept, automatic = run(root, {"preset": "papirus", "customTheme": "Nope"}, {"customTheme": "Nope"})
            self.assertTrue(kept["text/x-python"].endswith("/icons/Papirus/64x64/mimetypes/text-x-python.svg"))
            self.assertEqual(automatic, iconsets.AUTO_ICONS)

    def test_a_name_that_could_leave_the_icon_roots_is_refused(self):
        for bad in ("../etc", "/abs", "a/b", "a\\b", "a\0b", "a\nb", "..", "x" * 129, "", "   ", None, 7):
            self.assertIsNone(iconsets.theme_name(bad), repr(bad))
        self.assertEqual(iconsets.theme_name(" Fluent Dark "), "Fluent Dark")
        with sandbox() as root:
            theme(root, "Papirus", files=["text-x-python.svg"])
            theme(root, "etc", files=["text-x-c.svg"])
            for bad in ("../etc", str(root / "data/icons/etc"), "et\0c"):
                (icons,) = run(root, {"preset": "papirus", "customTheme": bad})
                self.assertNotIn("text/x-c", icons, bad)
                self.assertIn("text/x-python", icons, bad)


TEMPLATE = (
    '<svg xmlns="http://www.w3.org/2000/svg"><rect fill="{{ icon_body }}" stroke="{{ icon_edge }}"/>'
    '<stop stop-color="{{icon_main}}"/><stop stop-color="{{ icon_main_end }}"/><path fill="{{ icon_paper }}"/>'
    '<path fill="{{ icon_shadow }}"/><path fill="{{ icon_contrast }}"/><path fill="{{ icon_mark }}"/></svg>'
)


def omarchy(root):
    """Omarchy's three Papercraft folders in the sandbox: rendered for the theme, the user's overlay, and stock."""
    folders = (root / "state/omarchy/current/icons", root / "config/omarchy/icons/papercraft",
               root / "omarchy/icons/papercraft")
    for folder in folders:
        folder.mkdir(parents=True)
    return folders


def default_app(root, mime, desktop, icon):
    apps = root / "data/applications"
    apps.mkdir(parents=True, exist_ok=True)
    (apps / desktop).write_text(f"[Desktop Entry]\nIcon={icon}\n")
    (root / "config").mkdir(exist_ok=True)
    (root / "config/mimeapps.list").write_text(f"[Default Applications]\n{mime}={desktop};\n")


class Papercraft(unittest.TestCase):
    def test_an_installed_papercraft_theme_comes_before_omarchys_folders(self):
        with sandbox() as root:
            theme(root, "Papercraft-Dark", files=["text-x-python.svg"])
            rendered, _, _ = omarchy(root)
            (rendered / "text-x-python.svg").write_text(SVG)
            (icons,) = run(root, {"preset": "papercraft", "variant": "dark"})
            self.assertTrue(icons["text/x-python"].endswith("/icons/Papercraft-Dark/64x64/mimetypes/text-x-python.svg"))

    def test_omarchys_folders_render_templates_with_the_accent_and_variant(self):
        with sandbox() as root:
            rendered, overlay, stock = omarchy(root)
            (rendered / "folder.svg").write_text(SVG)
            (overlay / "folder.svg.tpl").write_text(TEMPLATE)
            (overlay / "text-x-generic.svg.tpl").write_text(TEMPLATE)
            (stock / "text-x-generic.svg").write_text(SVG)
            (stock / "org.example.Editor.svg.tpl").write_text(TEMPLATE.replace("<svg ", "<svg id=\"editor\" "))
            default_app(root, "text/x-python", "editor.desktop", "org.example.Editor")
            plain, red = run(root, {"preset": "papercraft", "variant": "dark"},
                             {"preset": "papercraft", "variant": "light", "color": "red"})
            self.assertEqual(plain["inode/directory"], str(rendered / "folder.svg"), "the rendered SVG wins")
            text = pathlib.Path(plain["text/*"])
            self.assertEqual(text.parent.name, "papercraft-default-dark", "the overlay template beats stock")
            self.assertIn('fill="#1d1f24"', text.read_text())
            self.assertIn('stop-color="#3584e4"', text.read_text())
            self.assertNotIn("{{", text.read_text())
            editor = pathlib.Path(plain["text/x-python"])
            self.assertIn('id="editor"', editor.read_text(), "the default app's own Papercraft icon")
            lit = pathlib.Path(red["text/*"]).read_text()
            self.assertIn('fill="#f5f5f7"', lit)
            self.assertIn('stop-color="#e62d42"', lit)
            folder = pathlib.Path(red["inode/directory"])
            self.assertEqual(folder.parent.name, "papercraft-red-light", "a plain SVG is recolored")
            self.assertNotIn("5294", folder.read_text().lower())
            self.assertTrue(all(not icon.endswith(".tpl") for icon in [*plain.values(), *red.values()]))

    def test_a_bad_template_a_fifo_or_an_outside_link_is_left_out(self):
        with sandbox() as root:
            rendered, overlay, stock = omarchy(root)
            (overlay / "text-x-generic.svg.tpl").write_text(TEMPLATE.replace("icon_mark", "icon_unknown"))
            os.mkfifo(rendered / "image-x-generic.svg")
            outside = root / "outside.svg"
            outside.write_text(SVG)
            (stock / "video-x-generic.svg").symlink_to(outside)
            (stock / "audio-x-generic.svg").write_text(SVG)
            (icons,) = run(root, {"preset": "papercraft"})
            self.assertEqual(set(icons), {"audio/*"})

    def test_without_papercraft_it_falls_back_to_automatic(self):
        with sandbox() as root:
            (icons,) = run(root, {"preset": "papercraft", "color": "red"})
            self.assertEqual(icons, iconsets.AUTO_ICONS)

    def test_automatic_variant_follows_omarchy_and_flea_templates_fill_completely(self):
        with sandbox() as root, mock.patch.dict(os.environ, environment(root), clear=True):
            self.assertEqual(papercraft.palette("default", "auto")["icon_body"], "#1d1f24")
            mode = root / "state/omarchy/current/theme/light.mode"
            mode.parent.mkdir(parents=True)
            mode.write_text("")
            self.assertEqual(papercraft.palette("default", "auto")["icon_body"], "#f5f5f7")
            colors = papercraft.palette("purple", "dark")
            templates = sorted((ROOT / "packaging/omarchy-icons/papercraft").glob("*.svg.tpl"))
            self.assertEqual(len(templates), 2)
            for variant in ("dark", "light"):
                filled = papercraft.palette("purple", variant)
                for template in templates:
                    made = papercraft.render(template.read_text(), filled)
                    self.assertIsNotNone(made, f"{template.name} {variant}")
                    self.assertNotIn("{{", made)
                    self.assertIn(f'stop-color="{filled["icon_main"]}"', made, f"{template.name} {variant}")
                    self.assertIn(f'stop-color="{filled["icon_main_end"]}"', made, f"{template.name} {variant}")
                    self.assertIn('fill="url(#main)"', made, f"{template.name} {variant}")
                    ElementTree.fromstring(made)
            self.assertNotEqual(papercraft.palette_key(colors), papercraft.palette_key(papercraft.palette("red", "dark")))


def no_raw_template(test, icons):
    """Asserts that no answered icon is a template or a file still holding template tokens."""
    for mime, icon in icons.items():
        test.assertFalse(icon.endswith(".tpl") or os.path.realpath(icon).endswith(".tpl"), mime)
        text = pathlib.Path(icon).read_text() if icon.startswith("/") else ""
        test.assertNotIn("{{", text, mime)
        test.assertNotIn("}}", text, mime)


class TemplateAliases(unittest.TestCase):
    def test_an_svg_link_to_a_template_is_filled_and_never_answered_raw(self):
        with sandbox() as root:
            rendered, overlay, stock = omarchy(root)
            (stock / "folder.svg.tpl").write_text(TEMPLATE)
            (rendered / "folder.svg").symlink_to(stock / "folder.svg.tpl")
            (stock / "editor.svg.tpl").write_text(TEMPLATE.replace("icon_mark", "icon_unknown"))
            (rendered / "text-plain.svg").symlink_to(stock / "editor.svg.tpl")
            (overlay / "audio.svg").write_text(SVG)
            (rendered / "audio-x-generic.svg").symlink_to(overlay / "audio.svg")
            asked = ({"preset": "papercraft", "variant": "dark"}, {"preset": "papercraft", "variant": "dark", "color": "red"})
            cold = run(root, *asked)
            warm = run(root, *asked)
            for plain, red in (cold, warm):
                for icons in (plain, red):
                    no_raw_template(self, icons)
                    self.assertNotIn("text/plain", icons, "a template with an unknown token is left out")
                    self.assertNotEqual(icons["inode/directory"], str(rendered / "folder.svg"))
                self.assertEqual(pathlib.Path(plain["inode/directory"]).parent.name, "papercraft-default-dark")
                self.assertIn('stop-color="#3584e4"', pathlib.Path(plain["inode/directory"]).read_text())
                self.assertIn('stop-color="#e62d42"', pathlib.Path(red["inode/directory"]).read_text())
                self.assertEqual(plain["audio/*"], str(rendered / "audio-x-generic.svg"), "a link to an SVG stays as it is")
            self.assertEqual(cold, warm)


class DesktopReads(unittest.TestCase):
    def test_a_fifo_desktop_entry_or_mimeapps_list_never_blocks(self):
        with sandbox() as root:
            rendered, _, _ = omarchy(root)
            (rendered / "folder.svg").write_text(SVG)
            apps = root / "data/applications"
            apps.mkdir(parents=True)
            (apps / "editor.desktop").write_text("[Desktop Entry]\nIcon=org.example.Editor\n")
            os.mkfifo(apps / "stalled.desktop")
            os.mkfifo(root / "elsewhere.desktop")
            (apps / "linked.desktop").symlink_to(root / "elsewhere.desktop")
            (apps / "big.desktop").write_text("[Desktop Entry]\nIcon=big\n" + "#" * desktop.MAX_DESKTOP_BYTES + "\n")
            (apps / "mimeapps.list").write_text(
                "[Default Applications]\ntext/x-python=stalled.desktop;linked.desktop;editor.desktop;\n"
                "text/x-c=big.desktop;\n")
            os.mkfifo(root / "config/mimeapps.list")
            started = time.monotonic()
            paper, mixed, apps_only = run(root, {"preset": "papercraft"}, {"preset": "papercraft", "useDesktopApps": True},
                                          {"preset": "desktop-apps"})
            self.assertLess(time.monotonic() - started, 10)
            self.assertEqual(paper["inode/directory"], str(rendered / "folder.svg"))
            self.assertEqual(mixed["text/x-python"], "org.example.Editor")
            self.assertEqual(apps_only, {"text/x-python": "org.example.Editor"})


class NativeFolders(unittest.TestCase):
    def test_the_sets_own_accent_folder_is_found_past_a_generic_folder(self):
        with sandbox() as root:
            path = theme(root, "Papirus", files=["inode-directory.svg", "text-x-python.svg"])
            places(path, ["folder.svg", "folder-red.svg"])
            red, green = run(root, {"preset": "papirus", "color": "red"}, {"preset": "papirus", "color": "green"})
            self.assertEqual(red["inode/directory"], str(path / "64x64/places/folder-red.svg"))
            self.assertEqual(pathlib.Path(green["inode/directory"]).parent.name, "papirus-green-auto")

    def test_an_accent_folder_in_a_smaller_places_folder_still_counts(self):
        with sandbox() as root:
            path = theme(root, "Papirus", files=["text-x-python.svg"])
            places(path, ["folder.svg"])
            places(path, ["folder-red.svg"], folder="16x16/places", size=16)
            (red,) = run(root, {"preset": "papirus", "color": "red"})
            self.assertEqual(red["inode/directory"], str(path / "16x16/places/folder-red.svg"))

    def test_an_accent_folder_alone_draws_the_folder(self):
        with sandbox() as root:
            papirus = theme(root, "Papirus", files=["text-x-python.svg"])
            places(papirus, ["folder-red.svg"])
            breeze = theme(root, "breeze")
            places(breeze, ["folder-red.svg"])
            mixed, alone = run(root, {"preset": "papirus", "color": "red"}, {"preset": "breeze", "color": "red"})
            self.assertEqual(next(iter(mixed)), "inode/directory")
            self.assertEqual(mixed["inode/directory"], str(papirus / "64x64/places/folder-red.svg"))
            self.assertIn("/papirus-red-auto/text-x-python-", mixed["text/x-python"])
            self.assertEqual(alone, {"inode/directory": str(breeze / "64x64/places/folder-red.svg")})


def mimeapps(root, config, lines, icon):
    """A config folder whose mimeapps.list maps each type to one desktop entry drawing icon."""
    apps = root / "data/applications"
    apps.mkdir(parents=True, exist_ok=True)
    (apps / f"{config}.desktop").write_text(f"[Desktop Entry]\nIcon={icon}\n")
    (root / config).mkdir()
    (root / config / "mimeapps.list").write_text(
        "[Default Applications]\n" + "".join(f"{mime}={config}.desktop;\n" for mime in lines))
    return str(root / config)


class MixedFolderFirst(unittest.TestCase):
    def test_no_count_or_size_of_default_apps_crowds_the_folder_out(self):
        with sandbox() as root:
            path = theme(root, "Papirus", files=["text-x-python.svg"])
            places(path, ["folder.svg", "folder-red.svg"])
            many = mimeapps(root, "many", ["text/x-python"] + [f"text/type-{n}" for n in range(1024)], "a")
            long_icon = "/icons/" + "b" * 900 + "/viewer.svg"
            wide = mimeapps(root, "wide", [f"text/wide-{n}" for n in range(600)], long_icon)
            asked = {"preset": "papirus", "color": "red", "useDesktopApps": True}
            (counted,) = run(root, asked, XDG_CONFIG_HOME=many)
            (sized,) = run(root, asked, XDG_CONFIG_HOME=wide)
            (apps_only,) = run(root, {"preset": "desktop-apps"}, XDG_CONFIG_HOME=many)
            native = str(path / "64x64/places/folder-red.svg")
            self.assertEqual(len(counted), 1024)
            self.assertEqual(list(counted)[:2], ["inode/directory", "text/x-python"])
            self.assertEqual(counted["inode/directory"], native)
            self.assertEqual(counted["text/x-python"], "a", "a default app still wins a file type")
            self.assertEqual(next(iter(sized)), "inode/directory")
            self.assertEqual(sized["inode/directory"], native)
            self.assertLess(len(sized), 600)
            self.assertEqual(sized["text/wide-0"], long_icon)
            self.assertEqual(len(apps_only), 1024)
            self.assertNotIn("inode/directory", apps_only)


class ControlCharacters(unittest.TestCase):
    def test_a_c1_control_anywhere_is_refused_and_the_set_stays(self):
        bad = "Test" + chr(0x81) + "Theme"
        for name in (bad, "a\x85b", "a\x9fb", "a\x7fb", "a\x1bb"):
            self.assertIsNone(iconsets.theme_name(name), repr(name))
            self.assertFalse(desktop.valid_icon("/icons/" + name + ".svg"), repr(name))
        self.assertTrue(desktop.valid_icon("/icons/a\u00a0b.svg"), "a no-break space is not a control")
        budget = plugin.Budget()
        budget.add("text/plain", "/icons/a\x81b.svg")
        self.assertEqual(budget.mapped, {})
        with sandbox() as root:
            theme(root, "Papirus", files=["text-plain.svg"])
            theme(root, bad, files=["image-png.svg"])
            (icons,) = run(root, {"preset": "papirus", "customTheme": bad})
            self.assertNotIn("image/png", icons)
            self.assertTrue(icons["text/plain"].endswith("/icons/Papirus/64x64/mimetypes/text-plain.svg"))
            self.assertFalse(any(iconsets.has_control(k + v) for k, v in icons.items()))
            gtk3 = root / "config/gtk-3.0/settings.ini"
            gtk3.parent.mkdir(parents=True)
            gtk3.write_text(f"[Settings]\ngtk-icon-theme-name={bad}\n")
            with mock.patch.dict(os.environ, environment(root), clear=True):
                self.assertEqual(desktop.desktop_icon_theme(), "hicolor")


class DesktopThemeParity(unittest.TestCase):
    def test_gtk4_and_kde_follow_flea_byte_cap_and_first_key(self):
        with sandbox() as root:
            config = root / "config"
            gtk4 = config / "gtk-4.0/settings.ini"
            kde = config / "kdeglobals"
            gtk4.parent.mkdir(parents=True)
            kde.write_text("[Icons]\nTheme=Kde\nTheme=Later\n")
            head = "[Settings]\ngtk-icon-theme-name=Gtk4\n"
            with mock.patch.dict(os.environ, environment(root), clear=True):
                gtk4.write_text(head + "#" * (desktop.MAX_SETTINGS_BYTES - len(head) - 1) + "\n")
                self.assertEqual(gtk4.stat().st_size, 65536)
                self.assertEqual(desktop.desktop_icon_theme(), "Gtk4")
                gtk4.write_text(head + "#" * (desktop.MAX_SETTINGS_BYTES - len(head)) + "\n")
                self.assertEqual(gtk4.stat().st_size, 65537)
                self.assertEqual(desktop.desktop_icon_theme(), "Kde", "a GTK 4 file past 64 KiB names no theme")
                gtk4.write_text("[Settings]\ngtk-icon-theme-name=First\ngtk-icon-theme-name=Gtk4\n")
                self.assertEqual(desktop.desktop_icon_theme(), "First")
                gtk4.unlink()
                self.assertEqual(desktop.desktop_icon_theme(), "Kde", "the first KDE key wins too")
                os.mkfifo(gtk4)
                self.assertEqual(desktop.desktop_icon_theme(), "Kde")

    def test_automatic_reads_home_icons_first_and_named_sets_keep_their_order(self):
        with sandbox() as root:
            for base, word in ((root / "home/.icons", "home"), (root / "data/icons", "data")):
                path = theme(root, "Space Theme", inherits="", files=["text-x-python.svg"], base=base)
                (path / "64x64/mimetypes/text-x-python.svg").write_text(f'<svg><path fill="#5294e2"/>{word}</svg>')
            red, named = run(root, {"color": "red"}, {"customTheme": "Space Theme"}, QS_ICON_THEME="Space Theme")
            self.assertTrue(pathlib.Path(red["text/x-python"]).read_text().endswith("home</svg>"))
            self.assertEqual(named["text/x-python"], str(root / "data/icons/Space Theme/64x64/mimetypes/text-x-python.svg"))
            with mock.patch.dict(os.environ, environment(root), clear=True):
                self.assertEqual(iconsets.icon_roots(True)[:2], [root / "home/.icons", root / "data/icons"])
                self.assertEqual(iconsets.icon_roots()[:2], [root / "data/icons", root / "home/.icons"])


class PruneRace(unittest.TestCase):
    def test_a_prune_that_loses_a_race_keeps_the_folder_marked(self):
        with sandbox() as root:
            base = root / "cache/flea/file-icons"
            for n in range(5):
                (owned(base / f"tela-red-dark{n}", n + 1) / f"text-x-c-{n:016x}.svg").write_text("<svg/>")
            real = os.rmdir

            def racing(name, dir_fd=None):
                # Another plugin process writes its first temporary file just before the folder goes.
                (base / name / temp_name(9, 1)).write_text("x")
                return real(name, dir_fd=dir_fd)

            with mock.patch.object(tint.os, "rmdir", racing), tint.Cache("papirus-red-auto", root / "cache") as cache:
                self.assertTrue(cache.prepare())
            self.assertEqual(len([p for p in base.iterdir() if p.name.startswith("tela-")]), 5)
            for n in range(2):
                old = base / f"tela-red-dark{n}"
                self.assertEqual(sorted(p.name for p in old.iterdir()), sorted([temp_name(9, 1), tint.MARKER]), n)
                self.assertEqual((old / tint.MARKER).read_bytes(), tint.MARKER_TEXT)
            for n in range(2):
                with tint.Cache(f"tela-red-dark{n}", root / "cache") as again:
                    self.assertTrue(again.prepare(), "the folder stays the plugin's own")



def installed_papercraft(root, suffix):
    """An installed Papercraft theme whose folder, red folder and text-plain SVG names link to templates."""
    path = root / "data/icons/Papercraft"
    folders = {"places": path / "64x64/places", "mimetypes": path / "64x64/mimetypes"}
    for folder in folders.values():
        folder.mkdir(parents=True)
    (path / "index.theme").write_text(
        "[Icon Theme]\nName=Papercraft\nDirectories=64x64/places,64x64/mimetypes\n\n"
        "[64x64/places]\nSize=64\nContext=Places\nType=Fixed\n\n"
        "[64x64/mimetypes]\nSize=64\nContext=MimeTypes\nType=Fixed\n")
    links = (("places", "folder", TEMPLATE), ("places", "folder-red", TEMPLATE.replace("<svg ", '<svg id="red" ')),
             ("mimetypes", "text-plain", TEMPLATE.replace("icon_mark", "icon_unknown")))
    for folder, stem, text in links:
        (folders[folder] / f"{stem}.svg{suffix}").write_text(text)
        (folders[folder] / f"{stem}.svg").symlink_to(f"{stem}.svg{suffix}")
    (folders["mimetypes"] / "image-png.svg").write_text(SVG)
    return folders


class InstalledTemplates(unittest.TestCase):
    def test_an_installed_papercraft_theme_never_answers_a_raw_template(self):
        self.assertTrue(iconsets.is_template("/icons/folder.svg.TPL"))
        self.assertFalse(iconsets.is_template("/icons/folder.svg"))
        for suffix in (".tpl", ".TPL"):
            with sandbox() as root:
                folders = installed_papercraft(root, suffix)
                asked = [{"preset": "papercraft", "variant": "dark", "color": c} for c in ("default", "red", "green")]
                cold = run(root, *asked)
                warm = run(root, *asked)
                for answers in (cold, warm):
                    for icons, color in zip(answers, ("blue", "red", "green")):
                        no_raw_template(self, icons)
                        self.assertNotIn("text/plain", icons, "a template with an unknown token is left out")
                        self.assertIn("image/png", icons, "the installed theme answers, not the fallback")
                        folder = pathlib.Path(icons["inode/directory"])
                        self.assertEqual(folder.parent.parent.name, "file-icons", suffix)
                        self.assertIn(f'stop-color="{iconsets.COLORS[color]}"', folder.read_text(), suffix)
                    plain, red, green = answers
                    self.assertEqual(plain["image/png"], str(folders["mimetypes"] / "image-png.svg"))
                    self.assertIn('id="red"', pathlib.Path(red["inode/directory"]).read_text(), "the own red folder")
                    self.assertNotIn('id="red"', pathlib.Path(green["inode/directory"]).read_text())
                self.assertEqual(cold, warm)


def png(path):
    """A valid 64x64 RGB PNG."""
    rows = b"".join(b"\0" + b"\x30\x60\x90" * 64 for _ in range(64))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", 64, 64, 8, 2, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows))
                     + chunk(b"IEND", b""))


def split_formats(root, png_base, svg_base):
    """Papirus in two roots: folder-red and text-plain as PNGs in one root and as SVGs in the other."""
    paths = {}
    for base, ext in ((png_base, "png"), (svg_base, "svg")):
        path = theme(root, "Papirus", inherits="", base=base)
        place = places(path, [])
        for target in (place / f"folder-red.{ext}", path / f"64x64/mimetypes/text-plain.{ext}"):
            png(target) if ext == "png" else target.write_text(f"<svg><title>{base.parent.name}</title></svg>")
        paths[ext] = (place / "folder-red.png", path / "64x64/mimetypes/text-plain.png")
    return paths


class RootOrderAcrossFormats(unittest.TestCase):
    def test_a_later_roots_svg_never_overrides_an_earlier_roots_png(self):
        with sandbox() as root:
            home, data = root / "home/.icons", root / "data/icons"
            paths = split_formats(root, home, data)
            mimes = home / "Papirus/64x64/mimetypes"
            png(mimes / "image-png.png")
            (mimes / "image-png.svg").write_text(SVG)
            (icons,) = run(root, {"preset": "auto", "color": "red"}, QS_ICON_THEME="Papirus")
            folder, text = paths["png"]
            self.assertEqual(icons["inode/directory"], str(folder), "Automatic reads ~/.icons first")
            self.assertEqual(icons["text/plain"], str(text))
            self.assertIn("/auto-red-auto/image-png-", icons["image/png"], "an SVG still beats a PNG in its folder")
        with sandbox() as root:
            home, data = root / "home/.icons", root / "data/icons"
            paths = split_formats(root, data, home)
            (icons,) = run(root, {"preset": "papirus", "color": "red"})
            folder, text = paths["png"]
            self.assertEqual(icons["inode/directory"], str(folder), "a named set reads XDG_DATA_HOME/icons first")
            self.assertEqual(icons["text/plain"], str(text))


# Every Unicode Cc character: C0, DEL and C1.
CONTROLS = [chr(c) for c in (*range(0x20), 0x7F, *range(0x80, 0xA0))]


class EdgeControls(unittest.TestCase):
    def test_every_control_at_either_edge_keeps_the_set_and_refuses_the_desktop_theme(self):
        self.assertEqual(len(CONTROLS), 65)
        self.assertTrue(all(unicodedata.category(c) == "Cc" for c in CONTROLS))
        with sandbox() as root:
            theme(root, "Papirus", files=["text-plain.svg"])
            theme(root, "TestTheme", files=["image-png.svg"])
            self.assertIn("image/png", answer(root, {"preset": "papirus", "customTheme": " TestTheme "}))
            for value in ("TestTheme", " TestTheme "):
                with mock.patch.object(os, "environ", environment(root, QS_ICON_THEME=value)):
                    self.assertIn("image/png", plugin.file_icons(plugin.read_settings({"color": "red"})))
            for control in CONTROLS:
                for name in (control + "TestTheme", "TestTheme" + control):
                    self.assertIsNone(iconsets.theme_name(name), repr(name))
                    icons = answer(root, {"preset": "papirus", "customTheme": name})
                    self.assertNotIn("image/png", icons, repr(name))
                    self.assertTrue(icons["text/plain"].endswith("/icons/Papirus/64x64/mimetypes/text-plain.svg"))
                    # A plain mapping lets the environment hold NUL as well, which a real one cannot.
                    with mock.patch.object(os, "environ", environment(root, QS_ICON_THEME=name)):
                        self.assertEqual(desktop.desktop_icon_theme(), "hicolor", repr(name))
                        icons = plugin.file_icons(plugin.read_settings({"color": "red"}))
                    self.assertNotIn("image/png", icons, repr(name))

    def test_desktop_files_split_only_at_line_ends_and_refuse_edge_controls(self):
        self.assertEqual(desktop.lines("a\x85b\x1cc\u2028d\r\ne\rf\r"), ["a\x85b\x1cc\u2028d", "e\rf\r"])
        with sandbox() as root:
            gtk3 = root / "config/gtk-3.0/settings.ini"
            gtk3.parent.mkdir(parents=True)
            gtk4 = root / "config/gtk-4.0/settings.ini"
            gtk4.parent.mkdir(parents=True)
            kde = root / "config/kdeglobals"
            with mock.patch.dict(os.environ, environment(root), clear=True):
                gtk3.write_text("[Settings]\r\ngtk-icon-theme-name = TestTheme\r\n", newline="")
                self.assertEqual(desktop.desktop_icon_theme(), "TestTheme", "CRLF ends a line")
                # A bare CR at EOF without LF stays inside its line and is refused across GTK 3, GTK 4, KDE and Omarchy.
                gtk3.write_text("[Settings]\ngtk-icon-theme-name=TestTheme\r", newline="")
                self.assertEqual(desktop.desktop_icon_theme(), "hicolor", "bare CR at EOF in GTK 3")
                gtk3.unlink()
                gtk4.write_text("[Settings]\ngtk-icon-theme-name=TestTheme\r", newline="")
                self.assertEqual(desktop.desktop_icon_theme(), "hicolor", "bare CR at EOF in GTK 4")
                gtk4.unlink()
                kde.write_text("[Icons]\nTheme=TestTheme\r", newline="")
                self.assertEqual(desktop.desktop_icon_theme(), "hicolor", "bare CR at EOF in KDE")
                kde.unlink()
                # A trailing LF ends the line and a trailing CR before it is CRLF; every other edge control is refused.
                for value in [c + "TestTheme" for c in CONTROLS if c != "\n"] + [
                        "TestTheme" + c for c in CONTROLS if c not in "\r\n"]:
                    gtk3.write_text(f"[Settings]\ngtk-icon-theme-name={value}\n", newline="")
                    self.assertEqual(desktop.desktop_icon_theme(), "hicolor", repr(value))
                state = root / "home/.local/state/omarchy/current/theme/icons.theme"
                state.parent.mkdir(parents=True)
                state.write_text("TestTheme\r\n", newline="")
                self.assertEqual(desktop.desktop_icon_theme(), "TestTheme")
                for value in ("TestTheme\r", "TestTheme\x85\n", "\x1cTestTheme\n", "TestTheme\u2028\x1f"):
                    state.write_text(value, newline="")
                    self.assertEqual(desktop.desktop_icon_theme(), "hicolor", repr(value))


if __name__ == "__main__":
    unittest.main()
