//! A v0.4.3 keys.toml corpus checks user binding compatibility in every preset.
use super::*;
use crate::keys::{
    Input, ALT, CONTROL, MODIFIER_MASK, PRESETS, PRESET_KEYS, SHARED_KEYS, SHIFT, SUPER,
};
use crate::ui_logic_settings_pages::pages::{user_key_refusals, user_key_rows, UserKeyFacts};

const CHECKSUMS: &str = "example.checksums:sha256";
// Based on the v0.4.3 reader (971695d0), with the Mac Properties move and user keys kept over the new Jump and palette defaults.
const GOLDEN: &str = include_str!("fixtures/user-v043/golden.txt");

fn corpus() -> Vec<(String, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/keys/fixtures/user-v043");
    let mut files: Vec<(String, String)> = std::fs::read_dir(dir)
        .expect("corpus dir")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .map(|path| {
            let name = path
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned();
            (name, std::fs::read_to_string(&path).expect("read"))
        })
        .collect();
    files.sort();
    files.extend(sweep());
    files
}

// Every chord the GUI listing table binds, written back to another action under the table v0.4.3 reads for its mods.
fn sweep() -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    for row in PRESET_KEYS.iter().chain(SHARED_KEYS) {
        // The Quick Look binding reuses the listing's i already in the legacy sweep, and v0.4.3 left F11 free.
        let added = matches!(row.action, "quickLookInfo" | "toggleFullscreen");
        if row.action.is_empty() || row.frontend == "tui" || added {
            continue;
        }
        // Keep generating the original v0.4.3 bytes and line numbers after new shorthand tables land.
        let shared = SHARED
            .iter()
            .filter(|(table, _)| matches!(*table, "code" | "text" | "shift" | "ctrl" | "ctrlshift"))
            .find(|(_, mods)| *mods == row.mods)
            .map(|(table, _)| *table);
        let action = if row.action == "toggleHidden" {
            "copy"
        } else {
            "toggleHidden"
        };
        let key = row.key.replace('\\', "\\\\").replace('"', "\\\"");
        blocks.push(match shared {
            Some(table) if row.preset == "all" => format!("[[{table}]]\nkey = \"{key}\"\naction = \"{action}\"\n"),
            _ => format!(
                "[[preset]]\nname = \"{}\"\nmods = \"{}\"\nkey = \"{key}\"\naction = \"{action}\"\n",
                row.preset, row.mods
            ),
        });
    }
    blocks
        .chunks(200)
        .enumerate()
        .map(|(n, chunk)| (format!("sweep-{n:02}"), chunk.concat()))
        .collect()
}

// The inputs a press can carry: each modifier set over letters, digits, symbols and named keys, with and without text.
fn inputs() -> Vec<(String, String, u8)> {
    let mut out = Vec::new();
    let named = [
        "Return",
        "Tab",
        "Escape",
        "Space",
        "Delete",
        "BackSpace",
        "PageDown",
        "PageUp",
        "Home",
        "End",
        "Left",
        "Right",
        "Up",
        "Down",
        "Insert",
    ];
    for mask in 0..=MODIFIER_MASK {
        let plain = mask & (CONTROL | ALT | SUPER) == 0;
        for c in "abcdefghijklmnopqrstuvwxyz0123456789".chars() {
            let shifted = mask & SHIFT != 0;
            let text = match (plain, shifted) {
                (false, _) => String::new(),
                (true, true) => c.to_ascii_uppercase().to_string(),
                (true, false) => c.to_string(),
            };
            out.push((c.to_string(), text, mask));
        }
        if plain {
            for symbol in "!@#$%^&*()[]{}<>?/\\\"';:,.=+-_~`|§".chars() {
                out.push((String::new(), symbol.to_string(), mask));
            }
        }
        for key in named
            .iter()
            .map(|k| k.to_string())
            .chain((1..=24).map(|n| format!("F{n}")))
        {
            out.push((key, String::new(), mask));
        }
    }
    out
}

fn digest(name: &str, text: &str) -> String {
    use std::fmt::Write;
    let projection = super::test_projection::projection();
    let keys = parse(text);
    let plugin = |id: &str| id == CHECKSUMS;
    let mut out = format!("== {name}\n");
    for problem in &keys.problems {
        let _ = writeln!(out, "problem {} {}", problem.line, problem.detail);
    }
    for preset in PRESETS {
        let _ = writeln!(out, "-- {preset}");
        let verdicts = keys.verdicts(preset, &plugin, &projection);
        for (binding, verdict) in keys.bindings.iter().zip(&verdicts) {
            let _ = writeln!(
                out,
                "b {} {} {} {verdict:?}",
                binding.line,
                binding.keys(),
                binding.action
            );
        }
        let mut facts = UserKeyFacts {
            keys: keys.clone(),
            plugins: vec![(CHECKSUMS.into(), "Verify Checksum…".into(), "hash".into())],
            catalog: Some(vec![CHECKSUMS.into(), "other.plugin:run".into()]),
            resolved: None,
        };
        facts.resolve(preset, &projection);
        for hint in user_key_refusals(&facts, preset) {
            let _ = writeln!(out, "hint {hint:?}");
        }
        for row in user_key_rows(&facts, preset) {
            for item in &row.items {
                let _ = writeln!(out, "row {} {:?} {}", item.keys, item.label, item.glyph);
            }
        }
        for (key, text, mask) in inputs() {
            let input = Input {
                key: &key,
                text: &text,
                modifiers: mask,
            };
            if let Some(found) = keys.find(preset, input, &plugin, &verdicts) {
                let _ = writeln!(
                    out,
                    "find {key:?} {text:?} {mask} {} {}",
                    found.line, found.action
                );
            }
        }
    }
    out
}

#[test]
fn v043_user_bindings_match_the_compatibility_digest_in_every_preset() {
    let actual: String = corpus()
        .iter()
        .map(|(name, text)| digest(name, text))
        .collect();
    if actual != GOLDEN {
        println!("BEGIN-GOLDEN\n{actual}END-GOLDEN");
        let first = actual.lines().zip(GOLDEN.lines()).position(|(a, b)| a != b);
        panic!("corpus digest differs from the compatibility fixture at line {first:?}");
    }
}
