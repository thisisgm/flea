//! Open in a saved share's Favorites menu asks for the same mount as a plain click on its row.
use super::*;
use crate::window::u07_tests::{press, read};
use flea::ui_logic_rail_places::rail::Kind;
use gpui::{point, px, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.advance_clock(Duration::from_millis(200));
        frame(cx);
    }
}

fn right_click(centre: &str, cx: &mut VisualTestContext) {
    let at: Vec<f32> = centre
        .split_whitespace()
        .map(|part| part.parse().unwrap())
        .collect();
    let position = point(px(at[0]), px(at[1]));
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Right,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Right,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    settle(cx);
}

/// Walks the drawn menu down to a row and presses Return on it.
fn pick(shell: &Entity<Shell>, row: &str, cx: &mut VisualTestContext) {
    for _ in 0..5 {
        if read(shell, cx, "contextMenuCursor", &[]) == row {
            break;
        }
        cx.simulate_keystrokes("down");
    }
    assert_eq!(read(shell, cx, "contextMenuCursor", &[]), row);
    cx.simulate_keystrokes("enter");
    settle(cx);
}

fn saved_favourite(
    label: &str,
    path: &str,
    recorder: Rc<Recorder>,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, VisualTestContext, String) {
    let (shell, mut cx, _lines) = open(recorder, cx);
    let settings = format!(
        r#"{{"menu":{{"hidden":[]}},"places":{{"rail":"shown","favourites":[{{"label":"{label}","path":"{path}"}}]}}}}"#
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let mut state = shell.launch.settings.data.clone();
            crate::g2::settings_pages::seams::merge(
                &mut state,
                &flea::jsondoc::parse(&settings).unwrap(),
            );
            shell.apply_settings(state, window, cx);
        })
    });
    settle(&mut cx);
    let index = shell.read_with(&cx, |shell, cx| {
        let places = shell.rail.as_ref().unwrap().places.read(cx);
        places
            .entries()
            .iter()
            .position(|entry| matches!(entry.kind, Kind::Favourite | Kind::Favorite))
            .expect("the saved Favorite's row")
    });
    let centre = read(&shell, &mut cx, "railRowCentre", &[&index.to_string()]);
    (shell, cx, centre)
}

/// The mount commands one way of opening the saved Favorite starts.
fn asked(uri: &str, menu: bool, cx: &mut TestAppContext) -> Vec<Vec<String>> {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, centre) = saved_favourite("Media", uri, recorder.clone(), cx);
    assert!(recorder.mounts().is_empty());
    if menu {
        right_click(&centre, &mut cx);
        let rows = read(&shell, &mut cx, "contextMenuEntries", &[]);
        assert_eq!(
            rows, "Open|-|Copy Path|Rename|Remove from Favorites",
            "only the rows that need a local folder are left out"
        );
        pick(&shell, "2", &mut cx);
        assert_eq!(
            cx.update(|_, cx| cx
                .read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap()),
            uri,
            "Copy Path copies the saved address"
        );
        assert!(recorder.mounts().is_empty());
        right_click(&centre, &mut cx);
        pick(&shell, "0", &mut cx);
    } else {
        press(&mut cx, &centre, 1);
    }
    settle(&mut cx);
    let jobs = recorder.jobs.borrow();
    let asked = recorder
        .mounts()
        .into_iter()
        .map(|at| jobs[at].argv.clone())
        .collect();
    drop(jobs);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    asked
}

#[gpui::test]
fn saved_share_menu_open_starts_the_mount_of_a_plain_click(cx: &mut TestAppContext) {
    for uri in ["smb://nas.test/media", "sftp://gm@nas.test/media"] {
        let clicked = asked(uri, false, cx);
        assert!(
            clicked.iter().flatten().any(|part| part.starts_with(uri)),
            "a click asks for the share: {clicked:?}"
        );
        assert_eq!(asked(uri, true, cx), clicked, "{uri}");
    }
}

#[gpui::test]
fn jobs_r5_invalid_favourite_offers_remove_without_open_or_mount(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, centre) = saved_favourite("", "smb://nas.test/media", recorder.clone(), cx);
    press(&mut cx, &centre, 1);
    settle(&mut cx);
    assert!(
        recorder.mounts().is_empty(),
        "plain click refused the record"
    );
    right_click(&centre, &mut cx);
    let rows = read(&shell, &mut cx, "contextMenuEntries", &[]);
    assert!(!rows.split('|').any(|row| row == "Open"), "{rows}");
    assert!(rows.contains("Remove from Favorites"), "{rows}");
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.menu.pending = Some(("open".into(), String::new()));
            assert!(shell.activate_place_menu(window, cx));
        });
    });
    settle(&mut cx);
    assert!(
        recorder.mounts().is_empty(),
        "menu dispatch refused the record"
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn jobs_r5_ftps_favourite_mounts_by_click_and_from_menu(cx: &mut TestAppContext) {
    let uri = "ftps://nas.test/media";
    let clicked = asked(uri, false, cx);
    assert!(!clicked.is_empty(), "the rail accepts a saved FTPS share");
    assert_eq!(asked(uri, true, cx), clicked);
}

#[gpui::test]
fn jobs_r5_local_favourite_with_scheme_punctuation_keeps_local_actions(cx: &mut TestAppContext) {
    for path in ["/tmp/flea-favorite/media://photos", "~/media://photos"] {
        for action in ["Open", "Open in New Tab", "Open in Terminal"] {
            let recorder = Rc::new(Recorder::default());
            let (shell, mut cx, centre) = saved_favourite("Media", path, recorder.clone(), cx);
            shell.update(&mut cx, |shell, _| {
                shell.opener[0].launch = |argv| {
                    assert_eq!(argv[1], "--terminal");
                    assert!(argv[2].starts_with('/') && argv[2].ends_with("media://photos"));
                    (Some(0), String::new())
                };
            });
            assert!(recorder.mounts().is_empty());
            right_click(&centre, &mut cx);
            let rows = read(&shell, &mut cx, "contextMenuEntries", &[]);
            for expected in ["Open", "Open in New Tab", "Open in Terminal"] {
                assert!(rows.split('|').any(|row| row == expected), "{path}: {rows}");
            }
            let index = rows.split('|').position(|row| row == action).unwrap();
            pick(&shell, &index.to_string(), &mut cx);
            assert!(recorder.mounts().is_empty(), "{path}: {action}");
            shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}
