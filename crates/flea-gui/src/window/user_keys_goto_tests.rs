//! `goto` user keys on a real Shell: the focused pane moves to the bound folder, and a bad path or entry is refused.
use crate::window::user_keys_tests::{await_keys, cleanup, mount, scratch};
use crate::{
    backend::{Backend, Event},
    navigation::history::Stack,
    state::Shell,
    window::pane::PaneHost,
};
use flea::{keys::user::Verdict, protocol::Reply, ui_logic_settings_pages::pages};
use gpui::{TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};

fn keys(root: &Path, text: &str) -> PathBuf {
    let file = root.join("keys.toml");
    std::fs::write(&file, text).unwrap();
    file
}

fn goto_y(path: &str) -> String {
    format!("[[ctrlshift]]\nkey = \"Y\"\naction = \"goto\"\npath = \"{path}\"\n")
}

type Wire = Box<dyn FnMut() -> Option<(usize, usize)>>;

// A backend whose request end stays open, so the pane's steps reach it; the fixture's own is dropped.
fn wire(shell: &gpui::Entity<Shell>, side: usize, cx: &mut VisualTestContext) -> Wire {
    let (backend, requests) = Backend::test_channel();
    shell.update(cx, |shell, _| {
        shell.panes[side].as_mut().unwrap().backend = Some(backend)
    });
    Box::new(requests)
}

// A listing number past the pane's last one (the mount's is 1), so its rows land.
const NEXT_LISTING: usize = 2;

// The backend's answer for `path`, so the pane shows it and is no longer busy.
fn land(shell: &gpui::Entity<Shell>, side: usize, path: &str, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        let listed = Reply::Listed {
            path: path.into(),
            total: 1,
        };
        shell.receive(side, Event::Reply(listed), window, cx);
        let rows = Reply::Rows {
            start: 0,
            rows: vec![flea::protocol::RowFacts::default()],
            listing: NEXT_LISTING,
        };
        shell.receive(side, Event::Reply(rows), window, cx);
    });
}

fn place(shell: &gpui::Entity<Shell>, side: usize, cx: &mut VisualTestContext) -> String {
    shell.update(cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().pane.place().to_owned()
    })
}

fn back(shell: &gpui::Entity<Shell>, side: usize, cx: &mut VisualTestContext) -> Vec<String> {
    shell.update(cx, |shell, _| {
        let host = shell.panes[side].as_ref().unwrap();
        host.nav
            .history
            .paths(Stack::Back)
            .into_iter()
            .map(str::to_owned)
            .collect()
    })
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

#[gpui::test]
fn a_goto_key_moves_the_focused_pane_and_back_returns(cx: &mut TestAppContext) {
    let root = scratch();
    let target = root.join("Downloads");
    std::fs::create_dir(&target).unwrap();
    let target = target.display().to_string();
    let (shell, cx) = mount(cx, keys(&root, &goto_y(&target)));
    let _wire = wire(&shell, 0, cx);
    shell.update(cx, |shell, _| {
        let verdicts = shell.user_keys.facts.current_verdicts("default").unwrap();
        assert_eq!(verdicts, &[Verdict::Live]);
        assert!(
            shell.user_keys.said.is_empty(),
            "{:?}",
            shell.user_keys.said
        );
    });
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 0, cx), target);
    assert_eq!(back(&shell, 0, cx), ["/files"]);
    land(&shell, 0, &target, cx);
    // Pressed again on the folder already shown, it adds no history.
    press(cx, "ctrl-shift-y");
    assert_eq!(back(&shell, 0, cx), ["/files"]);
    // The default preset's Back key.
    press(cx, "shift-h");
    assert_eq!(place(&shell, 0, cx), "/files");
    cleanup(&root);
}

#[gpui::test]
fn a_goto_key_expands_the_home_folder(cx: &mut TestAppContext) {
    let root = scratch();
    std::fs::create_dir(root.join("Downloads")).unwrap();
    let (shell, cx) = mount(cx, keys(&root, &goto_y("~/Downloads")));
    let _wire = wire(&shell, 0, cx);
    shell.update(cx, |shell, _| shell.strip.home = root.display().to_string());
    press(cx, "ctrl-shift-y");
    assert_eq!(
        place(&shell, 0, cx),
        root.join("Downloads").display().to_string()
    );
    cleanup(&root);
}

#[gpui::test]
fn a_bare_tilde_goes_to_the_home_folder(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, cx) = mount(cx, keys(&root, &goto_y("~")));
    let _wire = wire(&shell, 0, cx);
    shell.update(cx, |shell, _| shell.strip.home = root.display().to_string());
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 0, cx), root.display().to_string());
    cleanup(&root);
}

#[gpui::test]
fn without_a_home_folder_a_tilde_path_leaves_the_pane_and_says_why(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, cx) = mount(cx, keys(&root, &goto_y("~")));
    let _wire = wire(&shell, 0, cx);
    shell.update(cx, |shell, _| shell.strip.home = String::new());
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 0, cx), "/files");
    let status = shell.update(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().status.to_string()
    });
    assert_eq!(status, "~ does not exist or cannot be reached.");
    cleanup(&root);
}

#[gpui::test]
fn of_two_goto_keys_on_one_chord_the_first_wins(cx: &mut TestAppContext) {
    let root = scratch();
    std::fs::create_dir(root.join("a")).unwrap();
    std::fs::create_dir(root.join("b")).unwrap();
    let a = root.join("a").display().to_string();
    let b = root.join("b").display().to_string();
    let text = format!("{}{}", goto_y(&a), goto_y(&b));
    let (shell, cx) = mount(cx, keys(&root, &text));
    let _wire = wire(&shell, 0, cx);
    shell.update(cx, |shell, _| {
        let verdicts = shell.user_keys.facts.current_verdicts("default").unwrap();
        assert_eq!(verdicts, &[Verdict::Live, Verdict::Repeated]);
    });
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 0, cx), a);
    cleanup(&root);
}

#[gpui::test]
fn in_dual_view_only_the_focused_pane_moves(cx: &mut TestAppContext) {
    let root = scratch();
    let target = root.display().to_string();
    let (shell, cx) = mount(cx, keys(&root, &goto_y(&target)));
    let _left = wire(&shell, 0, cx);
    shell.update(cx, |shell, _| {
        let host = PaneHost::new("/right".into(), None, 620., &shell.locale);
        shell.panes[1] = Some(host);
    });
    let _right = wire(&shell, 1, cx);
    land(&shell, 1, "/right", cx);
    shell.update(cx, |shell, cx| {
        shell.view = crate::window::startup::View::Dual;
        shell.focus_pane(1, cx);
        assert_eq!(shell.focus_side, 1);
    });
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 1, cx), target);
    assert_eq!(place(&shell, 0, cx), "/files");
    cleanup(&root);
}

#[gpui::test]
fn a_missing_folder_or_a_file_leaves_the_pane_and_says_why(cx: &mut TestAppContext) {
    let root = scratch();
    std::fs::write(root.join("notes.txt"), "x").unwrap();
    let missing = root.join("gone").display().to_string();
    let file = root.join("notes.txt").display().to_string();
    let text = format!(
        "{}[[ctrlshift]]\nkey = \"U\"\naction = \"goto\"\npath = \"{file}\"\n",
        goto_y(&missing)
    );
    let (shell, cx) = mount(cx, keys(&root, &text));
    let _wire = wire(&shell, 0, cx);
    let status = |shell: &gpui::Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update(cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().status.to_string()
        })
    };
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 0, cx), "/files");
    assert_eq!(
        status(&shell, cx),
        format!("{missing} does not exist or cannot be reached.")
    );
    press(cx, "ctrl-shift-u");
    assert_eq!(place(&shell, 0, cx), "/files");
    assert_eq!(status(&shell, cx), format!("{file} is not a folder."));
    assert!(back(&shell, 0, cx).is_empty());
    cleanup(&root);
}

#[gpui::test]
fn a_bad_goto_entry_is_refused_on_stderr_and_in_settings(cx: &mut TestAppContext) {
    let root = scratch();
    let text = "[[ctrlshift]]\nkey = \"Y\"\naction = \"goto\"\n\
                [[ctrlshift]]\nkey = \"U\"\naction = \"goto\"\npath = \"Downloads\"\n\
                [[ctrlshift]]\nkey = \"I\"\naction = \"settings\"\npath = \"/tmp\"\n\
                [[ctrlshift]]\nkey = \"O\"\naction = \"goto\"\npath = \"smb://host/share\"\n";
    let (shell, cx) = mount(cx, keys(&root, text));
    shell.update(cx, |shell, _| {
        assert!(shell.user_keys.facts.keys.bindings.is_empty());
        let said: Vec<&str> = shell
            .user_keys
            .said
            .iter()
            .map(|line| line.rsplit_once(": ").unwrap().1)
            .collect();
        assert_eq!(
            said,
            [
                "goto needs a path",
                "path must be absolute or start with ~",
                "path is only for goto",
                "path must be absolute or start with ~",
            ]
        );
        assert!(shell.user_keys.said[0].contains("keys.toml:1:"));
        let hints: Vec<String> = pages::user_key_rows(&shell.user_keys.facts, "default")
            .iter()
            .map(|row| row.label.resolve(&shell.locale.catalog))
            .collect();
        for line in [1, 4, 8, 12] {
            let hint = format!("Line {line} of keys.toml is not a binding.");
            assert!(hints.contains(&hint), "{hints:?}");
        }
    });
    cleanup(&root);
}

#[gpui::test]
fn settings_lists_each_goto_key_as_go_to_its_path(cx: &mut TestAppContext) {
    let root = scratch();
    let text = format!(
        "{}[[ctrlshift]]\nkey = \"U\"\naction = \"goto\"\npath = \"/srv/projects\"\n",
        goto_y("~/Downloads")
    );
    let (shell, cx) = mount(cx, keys(&root, &text));
    shell.update(cx, |shell, _| {
        let rows = pages::user_key_rows(&shell.user_keys.facts, "default");
        let row = rows
            .iter()
            .find(|row| row.id == pages::USER_KEYS)
            .expect("Your Keys row");
        let items: Vec<(&str, String)> = row
            .items
            .iter()
            .map(|item| {
                let label = item.label.resolve(&shell.locale.catalog);
                (item.keys.as_str(), label)
            })
            .collect();
        assert_eq!(
            items,
            [
                ("ctrl-shift-y", "Go to ~/Downloads".to_owned()),
                ("ctrl-shift-u", "Go to /srv/projects".to_owned()),
            ]
        );
    });
    cleanup(&root);
}

#[gpui::test]
fn a_preset_chord_is_refused_unless_goto_replaces_it(cx: &mut TestAppContext) {
    let root = scratch();
    let target = root.display().to_string();
    let taken = format!("[[ctrl]]\nkey = \"C\"\naction = \"goto\"\npath = \"{target}\"\n");
    let file = keys(&root, &taken);
    let (shell, cx) = mount(cx, file.clone());
    let _wire = wire(&shell, 0, cx);
    shell.update(cx, |shell, _| {
        let verdicts = shell.user_keys.facts.current_verdicts("default").unwrap();
        assert_eq!(verdicts, &[Verdict::Taken("copy")]);
    });
    press(cx, "ctrl-c");
    assert_eq!(place(&shell, 0, cx), "/files");
    std::fs::write(&file, format!("{taken}replaces = \"copy\"\n")).unwrap();
    await_keys(|| {
        cx.run_until_parked();
        shell.update(cx, |shell, _| {
            shell.user_keys.facts.current_verdicts("default") == Some(&[Verdict::Replaces("copy")])
        })
    });
    press(cx, "ctrl-c");
    assert_eq!(place(&shell, 0, cx), target);
    cleanup(&root);
}

#[gpui::test]
fn an_edited_goto_binding_applies_without_a_restart(cx: &mut TestAppContext) {
    let root = scratch();
    std::fs::create_dir(root.join("a")).unwrap();
    std::fs::create_dir(root.join("b")).unwrap();
    let a = root.join("a").display().to_string();
    let b = root.join("b").display().to_string();
    let file = keys(&root, &goto_y(&a));
    let (shell, cx) = mount(cx, file.clone());
    let _wire = wire(&shell, 0, cx);
    std::fs::write(&file, goto_y(&b)).unwrap();
    await_keys(|| {
        cx.run_until_parked();
        shell.update(cx, |shell, _| {
            let bindings = &shell.user_keys.facts.keys.bindings;
            bindings.first().and_then(|binding| binding.path.as_deref()) == Some(b.as_str())
        })
    });
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 0, cx), b);
    cleanup(&root);
}

#[gpui::test]
fn a_goto_path_keeps_its_trailing_space(cx: &mut TestAppContext) {
    let root = scratch();
    std::fs::create_dir(root.join("reports")).unwrap();
    std::fs::create_dir(root.join("reports ")).unwrap();
    let spaced = root.join("reports ").display().to_string();
    let (shell, cx) = mount(cx, keys(&root, &goto_y(&spaced)));
    let _wire = wire(&shell, 0, cx);
    press(cx, "ctrl-shift-y");
    assert_eq!(place(&shell, 0, cx), spaced);
    cleanup(&root);
}

#[gpui::test]
fn a_goto_check_that_finishes_late_leaves_a_newer_destination(cx: &mut TestAppContext) {
    let root = scratch();
    for name in ["a", "b", "c"] {
        std::fs::create_dir(root.join(name)).unwrap();
    }
    let [a, b, c] = ["a", "b", "c"].map(|name| root.join(name).display().to_string());
    let (shell, cx) = mount(cx, keys(&root, ""));
    let _wire = wire(&shell, 0, cx);
    // Two presses before either check answers: the later one wins.
    shell.update_in(cx, |shell, window, cx| {
        shell.goto_key(&a, window, cx);
        shell.goto_key(&b, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(place(&shell, 0, cx), b);
    // The pane moved by other means while the check ran: it stays where it went.
    shell.update_in(cx, |shell, window, cx| {
        shell.goto_key(&a, window, cx);
        let _ = shell.step(
            0,
            crate::window::navigate::Step::OpenPlace(c.clone()),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(place(&shell, 0, cx), c);
    cleanup(&root);
}
