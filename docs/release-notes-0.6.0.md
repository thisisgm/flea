# Flea 0.6.0

- Bundled AirDrop client and system radio service (`flea-airdrop` and `flea-airdropd`), built-in Flux peer-to-peer sharing plugin, and top 10 in-tree cloud drive sidebar place plugins with lifted row and transfer timeout limits.
- Native zero-dependency jailed CPU previews and thumbnails for ASCII and binary DXF drawings (#766, @muellan), CPU 3D mesh (STL, OBJ, 3MF, G-code, BGCode), WebP, and QOI thumbnails (#402, @k-kostin), plus Tier 2 CPU fallbacks for OFF meshes, ZIP/KRA/ORA/CBZ/EPUB/ODF/OOXML containers, audio cover art, PSD/PSB, optional FreeType fonts, HDR, and TGA.
- Interactive visual keyboard shortcut editor (#435, @erikrjohansson), custom `goto` folder jump keybindings (#726, @ecruzolivera), and unified custom keybind dispatch, punctuation handling, and atomic keymap saving (#750, @muellan).
- Unified visual design system and control tokens, Icons settings UI with curated presets, whole-filename and folder-pattern matching in icon packs (#749, @CompilingThings), simplified Settings > Menus switches with `scrollKeepsCursor` (#579, @filip-spaldon), header sidebar toggle when hidden (#524, @kevinbsr), and aligned plugin icons, swatches, and menu glyphs.
- Quick Look trackpad pinch and Ctrl+wheel zoom with pan (#505, #511, @MDrueke) and smart adaptive edge-aware backdrop with keyboard matte cycling for transparent images (#518, #723, @Motzemoere).
- File chooser portal parity: New Folder button in directory and save pickers (#431, @ciphercore), modified-time column and sort toggle (#460, @marcusorjames; #725, @meviusisback), shared Search and Filter behavior, and `goHome` plus keyboard navigation parity.
- Native same-mount rename moves on `fuse.megafs` (#768, @nimatrueway) and server-side rename first for `fuse.rclone` directories (#747, @rrryazand).
- Added `packaging/flea.usage.kdl` CLI spec, `packaging/flea.1` manpage, packslip release attestation, `tak.toml` CLI instruction benchmarks, `mise.toml`/`mise.lock` pinned developer tooling, and hardened CI workflow and test reliability.

Thanks to @ciphercore, @CompilingThings, @ecruzolivera, @erikrjohansson, @filip-spaldon, @k-kostin, @kevinbsr, @marcusorjames, @MDrueke, @meviusisback, @Motzemoere, @muellan, @nimatrueway, and @rrryazand.
