//! The palette lists and runs what the context menu offers for the same selection, from the same capture.
use super::command_palette_tests::shell_with_files;
use crate::{backend::Backend, state::Shell};
use flea::{
    json::{field_str, field_usize},
    protocol::RowFacts,
    ui_logic_context_menus::{refresh, Entry},
    ui_logic_settings_pages::sheet::{self, Candidate, Decision},
};
use gpui::{Entity, TestAppContext, VisualTestContext};

#[path = "command_palette_menu_capture_tests.rs"]
mod capture;

const FILE: u32 = 0o100644;
const FOLDER: u32 = 0o040755;

fn has(line: &str, key: &str, value: &str) -> bool {
    field_str(line, key).as_deref() == Some(value)
}

fn asked<'a>(lines: &'a [String], op: &str) -> Vec<&'a String> {
    lines
        .iter()
        .filter(|line| has(line, "c", "menuaction") && has(line, "op", op))
        .collect()
}

fn id_of(line: &str) -> usize {
    field_usize(line, "id").expect("a request id")
}

fn receive(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: &str) {
    shell.update_in(cx, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(line), window, cx)
    });
    cx.run_until_parked();
}

/// What the backend answers a menu's request with; a row's own validation stays unanswered, so nothing runs.
fn answer(line: &str, kinds: &str) -> Option<String> {
    let id = field_usize(line, "id")?;
    let op = field_str(line, "op").unwrap_or_default();
    match (field_str(line, "c")?.as_str(), op.as_str()) {
        ("menuaction", "snapshot") => Some(format!(
            r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true,"kinds":[{kinds}]}}"#
        )),
        ("menuaction", "validate") if has(line, "action", "__menuScripts") => Some(format!(
            r#"{{"t":"menuaction","id":{id},"op":"validate","action":"__menuScripts","ok":true,"paths":["/files/a"]}}"#
        )),
        ("menuaction", "applications") => Some(format!(
            r#"{{"t":"menuaction","id":{id},"op":"applications","ok":true,"applications":[{{"id":"org.fixture.Editor","label":"Editor","icon":"","default":true}}]}}"#
        )),
        ("actions", "list") => Some(format!(
            r#"{{"t":"actions","id":{id},"actions":[{{"id":"script:hello","name":"Hello","mode":"run","script":true,"mime":[]}}]}}"#
        )),
        ("formats", _) => Some(format!(
            r#"{{"t":"formats","id":{id},"archive":["zip","tar"],"convert":true,"extract":{{"archive":true,"sevenZip":true,"zip":true}},"providers":{{}}}}"#
        )),
        ("tagstates", _) => Some(format!(
            r#"{{"t":"tagstates","id":{id},"listing":1,"applied":[],"mixed":[]}}"#
        )),
        ("shebang", _) => Some(format!(
            r#"{{"t":"shebang","path":"{}","id":{id},"hasShebang":true}}"#,
            field_str(line, "path").unwrap()
        )),
        _ => None,
    }
}

/// Answers every request until the capture rests, and hands back all that was asked.
fn settle(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    sent: &mut impl FnMut() -> Vec<String>,
    kinds: &str,
) -> Vec<String> {
    let mut all = Vec::new();
    loop {
        cx.run_until_parked();
        let lines = sent();
        if lines.is_empty() {
            return all;
        }
        for reply in lines.iter().filter_map(|line| answer(line, kinds)) {
            receive(shell, cx, &reply);
        }
        all.extend(lines);
    }
}

fn rows(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Candidate> {
    shell.read_with(cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().expect("the palette is open");
        sheet::unique(&view.read(cx).sheet.palette_candidates())
    })
}

fn offered(rows: &[Candidate], action: &str, leaf: &str) -> bool {
    // The sort flyout's leaves are commands of their own in the palette.
    let sorted = match leaf {
        "name" => "sortName",
        "size" => "sortSize",
        "mtime" => "sortModified",
        "btime" => "sortCreated",
        "kind" => "sortKind",
        _ => "sortDefault",
    };
    rows.iter().any(|row| match sheet::dispatch(row) {
        Decision::Menu {
            menu_action,
            leaf: held,
        }
        | Decision::Confirm {
            menu_action,
            leaf: held,
        } => menu_action == action && held == leaf,
        Decision::Action { action: held } => {
            (leaf.is_empty() && held == action) || (action == "sort" && held == sorted)
        }
        _ => false,
    })
}

/// Every choice a menu can run: its enabled rows, and the enabled leaves of its flyouts.
fn choices(entries: &[Entry]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for row in entries
        .iter()
        .filter(|row| !row.separator && !row.disabled && !row.busy && !row.pending)
    {
        match &row.submenu {
            None => out.push((row.action.to_string(), String::new())),
            Some(leaves) => out.extend(
                leaves
                    .iter()
                    .filter(|leaf| !leaf.separator && !leaf.disabled)
                    .map(|leaf| (row.action.to_string(), leaf.id.to_string())),
            ),
        }
    }
    out
}

fn open(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
}

fn run(shell: &Entity<Shell>, cx: &mut VisualTestContext, action: &str, leaf: &str) {
    shell.update(cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().expect("the palette is open");
        view.update(cx, |view, _| {
            let label = sheet::unique(&view.sheet.palette_candidates())
                .iter()
                .find(|row| {
                    matches!(sheet::dispatch(row), Decision::Menu { menu_action, leaf: held }
                        if menu_action == action && held == leaf)
                })
                .unwrap_or_else(|| panic!("the palette offers {action} {leaf}"))
                .label
                .resolve(&view.sheet.catalog);
            view.sheet.query_changed(label);
            view.sheet.cursor = view
                .sheet
                .ranked
                .iter()
                .position(|row| {
                    matches!(sheet::dispatch(row), Decision::Menu { menu_action, leaf: held }
                        if menu_action == action && held == leaf)
                })
                .expect("its own words find the row");
        });
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn fixture(
    files: &[(&str, u32)],
    marked: &[usize],
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    VisualTestContext,
    impl FnMut() -> Vec<String> + use<>,
) {
    let names: Vec<&str> = files.iter().map(|(name, _)| *name).collect();
    let (shell, mut cx, mut sent) = shell_with_files(&names, cx);
    shell.update(&mut cx, |shell, _| {
        // Nothing hidden, so the drawn menu offers every row the selection can use.
        shell.launch.settings.data = flea::jsondoc::parse(r#"{"menu":{"hidden":[]}}"#).unwrap();
        let host = shell.panes[0].as_mut().unwrap();
        let held = &host.pane.held;
        host.pane.held = std::rc::Rc::new(crate::list::pane::Held {
            listing: held.listing,
            total: files.len(),
            start: 0,
            rows: files
                .iter()
                .map(|&(name, mode)| RowFacts {
                    name: name.into(),
                    mode,
                    dir: mode == FOLDER,
                    ..Default::default()
                })
                .collect(),
        });
        *host.selected = marked.to_vec();
    });
    cx.run_until_parked();
    let _ = sent();
    (shell, cx, sent)
}

#[gpui::test]
fn every_choice_the_context_menu_can_run_is_offered_and_accepted_by_the_palette(
    cx: &mut TestAppContext,
) {
    let none: &[&str] = &[];
    let run = [("run.sh", FILE)];
    let folder = [("album", FOLDER)];
    let texts = [("a.txt", FILE), ("b.txt", FILE)];
    let mixed = [("a.png", FILE), ("b.png", FILE), ("c", FOLDER)];
    let zip = [("a.zip", FILE)];
    // Files, marks, backend kinds, whether the folder's own menu opens, choices the menu must offer, and left out.
    let cases = [
        (
            &run[..],
            &[][..],
            "33188",
            false,
            &["makeExecutable", "openWith", "compress"][..],
            none,
        ),
        (&folder, &[], "16877", false, &["addFavourite"], none),
        (
            &texts,
            &[0, 1],
            "33188,33188",
            false,
            &["compare", "openWith"],
            none,
        ),
        (
            &mixed,
            &[0, 1, 2],
            "33188,33188,16877",
            false,
            &["compress"],
            none,
        ),
        (&zip, &[], "33188", false, &["extract"], none),
        // An empty folder has nothing to select, and the palette says so on the row.
        (
            &[],
            &[],
            "",
            true,
            &["newFolder", "sort"],
            &["selectAll", "invertSelection"],
        ),
        // The palette acts on the cursor's item, so it never pins the folder around a file.
        (
            &texts,
            &[],
            "33188",
            true,
            &["newFolder", "selectAll"],
            &["addFavourite"],
        ),
    ];
    for (files, marked, kinds, background, required, left_out) in cases {
        let (shell, mut cx, mut sent) = fixture(files, marked, cx);
        shell.update_in(&mut cx, |shell, window, cx| {
            if background {
                shell.open_menu(0, None, (300., 200.), window, cx);
            } else {
                shell.menu_keyboard_open(window, cx);
            }
        });
        settle(&shell, &mut cx, &mut sent, kinds);
        let wanted = shell.read_with(&cx, |shell, _| choices(&shell.menu_entries()));
        for action in required {
            assert!(
                wanted.iter().any(|(held, _)| held == action),
                "{files:?}: the fixture's own menu offers {action}: {wanted:?}"
            );
        }
        shell.update_in(&mut cx, |shell, window, cx| shell.retire_menu(window, cx));
        let _ = sent();

        open(&mut cx);
        settle(&shell, &mut cx, &mut sent, kinds);
        let listed = rows(&shell, &mut cx);
        let missing: Vec<_> = wanted
            .iter()
            .filter(|(action, leaf)| !offered(&listed, action, leaf))
            .map(|(action, _)| action.as_str())
            .collect();
        assert_eq!(missing, left_out, "{files:?}: missing from the palette");
        // A folder choice over listed items runs as the palette's own command, outside this capture.
        let captured = !background || files.is_empty();
        let refused: Vec<_> = shell.read_with(&cx, |shell, _| {
            wanted
                .iter()
                .filter(|_| captured)
                .filter(|(action, leaf)| {
                    let live = shell.menu_choice_entries(action, leaf);
                    refresh::validate_choice(&live, action, leaf, false).is_err()
                })
                .cloned()
                .collect()
        });
        assert!(refused.is_empty(), "{files:?}: refused {refused:?}");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}
