// tests/js/settings.js: every pane row a section draws, and every value a control holds.
use super::super::rows::{first_row, focusable, step_row, Kind};
use super::super::test_support::say;
use super::*;
use crate::jsondoc::parse;
use crate::keys::{action_group, binding_rows, lookup, Context, Frontend, Input, PRESETS};

fn json(text: &str) -> Json {
    parse(text).expect("fixture parses")
}

fn display(text_size: &str, base: u32, scale: f64) -> Vec<Row> {
    let data = json(&format!(r#"{{"display":{{"textSize":{text_size}}}}}"#));
    display_rows(&State {
        base_size: base,
        monitor_scale: scale,
        ..State::new(&data)
    })
}

fn view(text: &str) -> Vec<Row> {
    view_rows(&State::new(&json(text)))
}

fn find<'a>(rows: &'a [Row], id: &str) -> &'a Row {
    rows.iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("no row {id}"))
}

fn kinds(rows: &[Row]) -> Vec<Kind> {
    rows.iter().map(|row| row.kind).collect()
}

fn labels(row: &Row) -> Vec<String> {
    row.labels.iter().map(say).collect()
}

#[test]
fn display_is_text_size_then_scale_then_appearance() {
    let rows = display(r#"{"mode":"system"}"#, 14, 1.);
    use Kind::*;
    assert_eq!(
        kinds(&rows),
        [
            Group, Choice, Ruler, Hint, Fact, Group, Fact, Hint, Group, Check, Check, Choice, Check,
            Check
        ]
    );
    assert_eq!(say(&find(&rows, "textMode").value), "Follow system");
    assert_eq!(
        labels(find(&rows, "textMode")),
        ["Follow system", "Override"]
    );
    assert_eq!(rows[2].stops, [9, 10, 11, 12, 14, 16, 20]);
    assert_eq!(rows[2].index, 4);
    let between = display(r#"{"mode":"system"}"#, 13, 1.);
    assert_eq!(between[2].index, 3);
    assert_eq!(
        say(&rows[3].label),
        "Ctrl+Shift++ and Ctrl+Shift+- step through them; Ctrl+Shift+0 follows system again."
    );
    assert_eq!(
        format!(
            "{}|{}|{:?}",
            say(&rows[4].label),
            say(&rows[4].value),
            rows[4].role
        ),
        "Effective|14 px|Live"
    );
    assert_eq!(
        format!("{}|{}", say(&between[4].value), say(&between[4].caption)),
        "13 px|System's own size. The ruler marks 12, the nearest stop."
    );
    assert_eq!(say(&rows[4].caption), "System's own size.");
    assert_eq!(say(&rows[6].value), "1x");
    assert_eq!(
        say(&display(r#"{"mode":"system"}"#, 14, 1.25)[6].value),
        "1.25x"
    );
    assert_eq!(
        say(&display(r#"{"mode":"system"}"#, 14, 0.)[6].value),
        "not reported"
    );
    assert_eq!(
        say(&display(r#"{"mode":"system"}"#, 14, f64::NAN)[6].value),
        "not reported"
    );
    assert_eq!(
        say(&rows[7].label),
        "Flea follows Hyprland's scale and does not change it."
    );
    assert_eq!(
        (rows[9].id.as_str(), rows[9].on),
        ("display.hyprlandIcons", false)
    );
}

#[test]
fn non_hyprland_display_keeps_scale_and_animation_without_hyprland_controls() {
    let data = json("{}");
    let rows = display_rows(&State {
        hyprland_session: false,
        hypr_animations: false,
        monitor_scale: 1.25,
        ..State::new(&data)
    });
    assert!(rows.iter().any(|row| say(&row.value) == "1.25x"));
    assert!(rows
        .iter()
        .all(|row| { row.id != "display.hyprlandIcons" && !say(&row.label).contains("Hyprland") }));
    let animations = find(&rows, "display.animations");
    assert!(animations.on && animations.available);
}

#[test]
fn animations_is_checked_until_the_row_or_hyprland_turns_it_off() {
    let rows = display(r#"{"mode":"system"}"#, 14, 1.);
    let row = find(&rows, "display.animations");
    assert_eq!(
        (say(&row.label).as_str(), row.on, row.available),
        ("Animations", true, true)
    );
    let off = json(r#"{"display":{"animations":false}}"#);
    assert!(!find(&display_rows(&State::new(&off)), "display.animations").on);
    let on = json(r#"{"display":{"animations":true}}"#);
    let hypr_off = display_rows(&State {
        hypr_animations: false,
        ..State::new(&on)
    });
    let row = find(&hypr_off, "display.animations");
    assert_eq!(
        (row.on, row.available),
        (false, false),
        "Hyprland's switch greys the row and reads unchecked"
    );
    let hint = &hypr_off[hypr_off
        .iter()
        .position(|row| row.id == "display.animations")
        .unwrap()
        + 1];
    assert_eq!(
        (hint.kind, say(&hint.label).as_str()),
        (
            Kind::Hint,
            "Hyprland's animations are off, so Flea's are too."
        )
    );
    assert!(!focusable(row));
    assert!(
        animations_on(&json("{}"), true),
        "a document from before the row animates"
    );
    assert!(!animations_on(&on, false));
}

#[test]
fn an_override_turns_the_ruler_into_the_control() {
    let follow = display(r#"{"mode":"system"}"#, 14, 1.);
    let pinned = display(r#"{"mode":16}"#, 14, 1.);
    assert_eq!(pinned.len(), follow.len());
    assert_eq!(say(&find(&pinned, "textMode").value), "Override");
    let effective = find(&pinned, "textEffective");
    assert_eq!(
        format!("{}|{}", say(&effective.value), say(&effective.caption)),
        "16 px|"
    );
    assert_eq!(pinned[2].index, 5);
    assert!(find(&pinned, "textStop").on);
    assert!(!find(&follow, "textStop").on);
}

#[test]
fn display_cursor_skips_read_only_rows() {
    let follow = display(r#"{"mode":"system"}"#, 14, 1.);
    assert_eq!(first_row(&follow), 1);
    assert_eq!(step_row(&follow, 1, 1), 9);
    assert_eq!(step_row(&follow, 9, 1), 10);
    let pinned = display(r#"{"mode":16}"#, 16, 1.);
    assert_eq!(step_row(&pinned, 1, 1), 2);
    assert_eq!(step_row(&pinned, 2, 1), 9);
}

#[test]
fn keys_pane_leads_with_the_preset_choice() {
    let data = json("{}");
    let keys = key_rows(&State {
        preset: "mac",
        ..State::new(&data)
    });
    assert_eq!(keys[1].kind, Kind::Choice);
    assert_eq!(say(&keys[1].value), "Mac");
    assert_eq!(
        labels(&keys[1]),
        ["Default", "Vim", "Mac", "Windows", "Commander"]
    );
    assert_eq!(
        format!("{:?}|{}", keys[2].kind, say(&keys[2].label)),
        "Hint|Keys change, actions do not."
    );
    assert_eq!(
        say(&key_rows(&State {
            preset: "windows",
            ..State::new(&data)
        })[1]
            .value),
        "Windows"
    );
    assert_eq!(
        say(&key_rows(&State {
            preset: "emacs",
            ..State::new(&data)
        })[1]
            .value),
        "emacs"
    );
    assert_eq!(
        say(&keys.last().unwrap().label),
        "Press ? for Keyboard Shortcuts."
    );
}

#[test]
fn every_preset_previews_six_bound_examples() {
    assert_eq!(PRESETS, ["default", "vim", "mac", "windows", "commander"]);
    let primary = [
        ("default", "y,p,dd"),
        ("vim", "yy,pp,D"),
        ("mac", "super-c,super-v,delete"),
        ("windows", "ctrl-c,ctrl-v,delete"),
        ("commander", "f5,f6,f8"),
    ];
    let data = json("{}");
    let mut total = 0;
    for (preset, keys) in primary {
        let section = key_rows(&State {
            preset,
            ..State::new(&data)
        });
        let preview = find(&section, "keyPreview");
        assert_eq!(preview.items.len(), 6, "{preset}");
        assert!(!focusable(preview));
        assert_eq!(
            preview.items[3..]
                .iter()
                .map(|i| i.keys.as_str())
                .collect::<Vec<_>>()
                .join(","),
            keys
        );
        let enter = lookup(
            preset,
            Context::Listing,
            Frontend::Gui,
            Input {
                key: "Return",
                text: "",
                modifiers: 0,
            },
        )
        .action();
        let label = binding_rows(preset, Frontend::Gui)
            .find(|r| action_group(r.action) == enter)
            .unwrap()
            .label_key;
        assert_eq!(preview.items[1].label.key(), Some(label), "{preset}");
        let marks: Vec<_> = preview.items.iter().map(|item| item.glyph).collect();
        let enter = if enter == "rename" {
            "rename"
        } else {
            "folder-open"
        };
        let fifth = if preset == "commander" {
            "folder-plus"
        } else {
            "clipboard"
        };
        assert_eq!(
            marks,
            ["move-horizontal", enter, "preview", "copy", fifth, "trash"],
            "{preset}"
        );
        for item in &preview.items[3..] {
            assert!(
                binding_rows(preset, Frontend::Gui)
                    .any(|r| r.keys == item.keys && Some(r.label_key) == item.label.key()),
                "{preset} {}",
                item.keys
            );
        }
        let table: Vec<_> = binding_rows(preset, Frontend::Gui).collect();
        assert!(table.len() > 20);
        for row in &table {
            assert_eq!(
                lookup(preset, Context::Listing, Frontend::Gui, row.input()).action(),
                row.action
            );
            total += 1;
        }
    }
    assert!(total > 100);
    let default = key_preview("default");
    let words: Vec<String> = default.iter().map(|i| say(&i.label)).collect();
    assert_eq!(
        words,
        [
            "Move cursor",
            "Open",
            "Quick Look",
            "Copy",
            "Paste",
            "Move to Trash"
        ]
    );
    // The arrows are prose, so the cell draws a catalog word in place of the key name (S3-2).
    for preset in PRESETS {
        for item in key_preview(preset) {
            let word = (item.keys == "arrows").then_some(Text::Key("settings.keys.arrows"));
            assert_eq!(
                item.word,
                word.unwrap_or(Text::Empty),
                "{preset} {}",
                item.keys
            );
        }
    }
    assert_eq!(say(&default[0].word), "arrows");
}

#[test]
fn no_preset_draws_a_hollow_hint() {
    let data = json(r#"{"preview":{"loadOn":"manual"}}"#);
    for preset in PRESETS {
        let state = State {
            preset,
            ..State::new(&data)
        };
        let mut drawn = display_rows(&state);
        drawn.extend(key_rows(&state));
        drawn.extend(preview_rows(&state));
        for row in drawn.iter().filter(|r| r.kind == Kind::Hint) {
            let text = say(&row.label);
            assert!(
                !text.trim().is_empty() && !text.starts_with(' ') && !text.contains("  "),
                "{preset}: {text:?}"
            );
        }
    }
    let hints = |state: &State<'_>, needle: &str| {
        display_rows(state)
            .into_iter()
            .chain(preview_rows(state))
            .filter(|r| r.kind == Kind::Hint && say(&r.label).contains(needle))
            .count()
    };
    let state = State::new(&data);
    assert!(
        hints(&state, "step through them").min(hints(&state, "loads the current selection")) >= 1
    );
}

#[path = "pages_tests/controls.rs"]
mod controls;
