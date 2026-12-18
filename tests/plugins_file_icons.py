"""The file-icons example's ten icon sets: folder names, variants, recolored accents and the answer's bounds."""
import contextlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
FOLDER = ROOT / "examples/plugins/file-icons"
sys.dont_write_bytecode = True
sys.path.insert(0, str(FOLDER))
import iconsets  # noqa: E402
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


def run(root, *settings):
    env = {
        "PATH": "/usr/bin:/bin",
        "HOME": str(root / "home"),
        "XDG_DATA_HOME": str(root / "data"),
        "XDG_DATA_DIRS": str(root / "none"),
        "XDG_CACHE_HOME": str(root / "cache"),
        "XDG_CONFIG_HOME": str(root / "config"),
    }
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
            self.assertEqual(icons["text/x-python"], str(cache / "text-x-python.svg"))
            text = (cache / "text-x-python.svg").read_text()
            self.assertNotIn("5294", text.lower())
            self.assertIn('fill="url(#abc)"', text)
            self.assertIn('href="#bad"', text)
            self.assertIn("fill:#ffffff", text)
            self.assertRegex(text, r"stroke:#[0-9a-f]{6}cc", "alpha digits are kept")
            self.assertEqual([p.name for p in cache.iterdir()], ["text-x-python.svg"])
            self.assertEqual(cache.stat().st_mode & 0o777, 0o700)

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
    def test_names_never_leave_the_folder_and_old_configs_are_pruned(self):
        with sandbox() as root:
            base = root / "cache/flea/file-icons"
            for n in range(6):
                (base / f"tela-red-dark{n}").mkdir(parents=True)
                os.utime(base / f"tela-red-dark{n}", (n, n))
            (base / "keep.me").mkdir()
            cache = tint.Cache("papirus-green-dark", base)
            self.assertTrue(cache.prepare())
            kept = sorted(p.name for p in base.iterdir())
            self.assertEqual(kept, ["keep.me", "papirus-green-dark", "tela-red-dark3", "tela-red-dark4", "tela-red-dark5"])
            for bad in ("../x", ".hidden", "a/b", "", "x" * 300):
                self.assertIsNone(cache.target(bad), bad)
            with self.assertRaises(ValueError):
                tint.Cache("../escape", base)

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


if __name__ == "__main__":
    unittest.main()
