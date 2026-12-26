//! Open in a saved share's Favorites menu asks for the same mount as a plain click on its row.
use super::*;
use crate::window::u07_tests::{press, read};
use flea::ui_logic_rail_places::rail::Kind;
use gpui::{point, px, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(200));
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

/// The mount commands one way of opening the saved Favorite starts.
fn asked(uri: &str, menu: bool, cx: &mut TestAppContext) -> Vec<Vec<String>> {
    let recorder = Rc::new(Recorder::default());
    let (shell, cx, _lines) = open(recorder.clone(), cx);
    let settings = format!(
        r#"{{"menu":{{"hidden":[]}},"places":{{"rail":"shown","favourites":[{{"label":"Media","path":"{uri}"}}]}}}}"#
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
    settle(cx);
    let index = shell.read_with(cx, |shell, cx| {
        let places = shell.rail.as_ref().unwrap().places.read(cx);
        places
            .entries()
            .iter()
            .position(|entry| matches!(entry.kind, Kind::Favourite | Kind::Favorite))
            .expect("the saved share's row")
    });
    let centre = read(&shell, cx, "railRowCentre", &[&index.to_string()]);
    assert!(recorder.mounts().is_empty());
    if menu {
        right_click(&centre, cx);
        let rows = read(&shell, cx, "contextMenuEntries", &[]);
        assert_eq!(
            rows, "Open|-|Copy Path|Rename|Remove from Favorites",
            "only the rows that need a local folder are left out"
        );
        pick(&shell, "2", cx);
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap()),
            uri,
            "Copy Path copies the saved address"
        );
        assert!(recorder.mounts().is_empty());
        right_click(&centre, cx);
        pick(&shell, "0", cx);
    } else {
        press(cx, &centre, 1);
    }
    settle(cx);
    let jobs = recorder.jobs.borrow();
    let asked = recorder
        .mounts()
        .into_iter()
        .map(|at| jobs[at].argv.clone())
        .collect();
    drop(jobs);
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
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
