//! The three Dual pane actions in the shortcut editor: Commander shows its arrows, and every preset can bind them.
use super::*;

const ACTIONS: [(&str, &str, &str, &str); 3] = [
    ("Focus left pane", "focusLeftPane", "ALT + ←", "f13"),
    ("Focus right pane", "focusRightPane", "ALT + →", "f14"),
    ("Open in other pane", "openInOtherPane", "CTRL + →", "f15"),
];

fn preset(f: &mut Fixture, name: &str) {
    f.open
        .handle
        .update(&mut f.open.cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                let patch = flea::jsondoc::Json::Obj(vec![(
                    "keys".into(),
                    flea::jsondoc::Json::Str(name.into()),
                )]);
                shell.change_settings(patch, window, cx);
                shell.open_sheet(window, cx);
            });
            f.open.view = root.shell.read(cx).settings.sheet.clone().unwrap();
        })
        .unwrap();
    draw(&mut f.open.cx);
}

// The keys the result row of `action` shows, or None without such a row.
fn shown(f: &Fixture, action: &str) -> Option<String> {
    f.open.view.read_with(&f.open.cx, |view, _| {
        let index = view.sheet.ranked.iter().position(|r| r.action == action)?;
        Some(view.sheet.result_keys(index).to_string())
    })
}

#[test]
fn the_editor_lists_the_pane_actions_with_their_keys_in_each_preset() {
    for name in keys::PRESETS {
        let mut f = Fixture::new();
        preset(&mut f, name);
        for (label, action, chord, _) in ACTIONS {
            f.search(label);
            let keys = shown(&f, action).unwrap_or_else(|| panic!("{name}: no row for {action}"));
            if name == "commander" {
                assert!(keys.contains(chord), "{action}: {keys}");
            } else {
                assert_eq!(keys, "", "{name} leaves {action} unbound");
            }
        }
    }
}

#[test]
fn every_preset_records_a_key_for_each_pane_action() {
    for name in keys::PRESETS {
        let mut f = Fixture::new();
        preset(&mut f, name);
        for (label, action, _, key) in ACTIONS {
            f.search(label);
            f.click(match action {
                "focusLeftPane" => "sheet-set-focusLeftPane",
                "focusRightPane" => "sheet-set-focusRightPane",
                _ => "sheet-set-openInOtherPane",
            });
            f.press(key);
            let written = user::parse(&f.contents());
            let made = written.bindings.iter().find(|b| b.action == action);
            assert_eq!(made.map(|b| b.keys()).as_deref(), Some(key), "{name}");
        }
    }
}
