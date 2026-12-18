"""The file-icons example's ten icon sets: folder names, variants, recolored accents and the answer's bounds."""
import contextlib
import errno
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[1]
FOLDER = ROOT / "examples/plugins/file-icons"
sys.dont_write_bytecode = True
sys.path.insert(0, str(FOLDER))
import iconsets  # noqa: E402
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


def theme(root, name, inherits="hicolor", files=(), folder="64x64/mimetypes", size=64):
    path = root / "data/icons" / name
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
    (path / tint.MARKER).write_text("")
    os.utime(path, (stamp, stamp))
    return path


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
        self.assertEqual(presets, ["auto", "desktop-apps"] + list(iconsets.PRESETS))
        self.assertEqual(len(presets), 12)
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
            (busy / ".tmp-77-live.svg").write_text("<svg/>")
            stale = busy / ".tmp-66-stale.svg"
            stale.write_text("<svg/>")
            os.utime(stale, (time.time() - 600,) * 2)
            (base / "tela-red-dark0/.tmp-88-live.svg").write_text("<svg/>")
            os.utime(base / "tela-red-dark0", (10, 10))
            with tint.Cache("papirus-green-dark", root / "cache") as cache:
                self.assertTrue(cache.prepare())
                for bad in ("../x", ".hidden", "a/b", "", "x" * 300):
                    self.assertIsNone(cache.write(str(root / "missing.svg"), bad, "#e62d42"), bad)
            kept = sorted(p.name for p in base.iterdir())
            self.assertEqual(kept, ["keep.me", "notes", "papirus-green-dark", "tela-red-dark0",
                                    "tela-red-dark3", "tela-red-dark4", "tela-red-dark5"])
            self.assertEqual((base / "notes/fixture.txt").read_text(), "not the plugin's\n")
            self.assertTrue((busy / ".tmp-77-live.svg").exists(), "a live write in the folder in use is kept")
            self.assertFalse(stale.exists(), "a temporary file older than a minute is swept")
            self.assertTrue((base / "tela-red-dark0/.tmp-88-live.svg").exists(), "a folder being written is kept")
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
                self.assertEqual(iconsets.desktop_icon_theme(), "Gtk3")
                state.mkdir(parents=True)
                (state / "icons.theme").write_text("Yaru-blue\n")
                self.assertEqual(iconsets.desktop_icon_theme(), "Yaru-blue")
            with mock.patch.dict(os.environ, env | {"QS_ICON_THEME": "Papirus"}, clear=True):
                self.assertEqual(iconsets.desktop_icon_theme(), "Papirus")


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


if __name__ == "__main__":
    unittest.main()
