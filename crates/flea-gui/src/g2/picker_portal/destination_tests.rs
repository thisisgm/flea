//! Drive the mounted destination chooser through the naming card and the portal reply.
use super::process::Line;
use super::tests::fixture::{fixture, Fixture};
use gpui::{px, size, Modifiers, TestAppContext};

const DIRECTORY: &str = r#"{"directory":true,"folder":"/d"}"#;
const SAVE_FILES: &str = r#"{"mode":"savefiles","folder":"/d"}"#;
const BUTTON: &str = "picker-new-folder";
const CARD: &str = "picker-folder-card";

fn empty(cx: &mut TestAppContext, request: &str) -> Fixture {
    let mut f = fixture(cx, request, None);
    f.listing
        .say(Line::Reply(r#"{"t":"listed","n":0,"path":"/d"}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|p| p.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f
}

fn click(f: &mut Fixture, id: &'static str) {
    let at = f.cx.debug_bounds(id).expect(id).center();
    f.cx.simulate_click(at, Modifiers::none());
    f.cx.run_until_parked_with_frame();
}

fn keys(f: &mut Fixture, keys: &str) {
    f.cx.simulate_keystrokes(keys);
    f.cx.run_until_parked();
}

#[gpui::test]
fn destination_tab_and_shortcut_open_the_card_in_both_views(cx: &mut TestAppContext) {
    for request in [DIRECTORY, SAVE_FILES] {
        for view in ["list", "grid"] {
            let mut f = empty(cx, request);
            f.update(|p, cx| p.set_view(view, cx));
            f.cx.run_until_parked();
            assert_eq!(
                f.picker.read_with(&f.cx, |p, cx| p
                    .browse
                    .listing
                    .read(cx)
                    .view_mode()
                    .to_owned()),
                view
            );
            assert!(f.read(|p| p.browse.filename.is_none()));
            assert!(f.cx.debug_bounds(BUTTON).is_some());
            keys(&mut f, "tab");
            assert_eq!(f.read(|p| p.chrome.focused), Some(BUTTON));
            keys(&mut f, "space");
            assert!(f.cx.debug_bounds(CARD).is_some());
            keys(&mut f, "escape");
            let listing = f.read(|p| p.focus.clone());
            assert!(f.cx.update(|window, _| listing.is_focused(window)));
            keys(&mut f, "ctrl-shift-n");
            assert!(f.cx.debug_bounds(CARD).is_some());
            assert!(f.checks.sent().is_empty());
        }
    }
}

#[gpui::test]
fn created_destination_is_listed_and_returned_to_the_caller(cx: &mut TestAppContext) {
    for request in [DIRECTORY, SAVE_FILES] {
        let mut f = empty(cx, request);
        click(&mut f, BUTTON);
        f.cx.simulate_input("Trip photos");
        keys(&mut f, "enter");
        assert_eq!(
            f.checks.sent(),
            [r#"{"c":"mkdir","path":"/d","name":"Trip photos"}"#]
        );
        f.checks.say(Line::Reply(
            r#"{"t":"made","ok":true,"path":"/d/Trip photos"}"#.into(),
        ));
        f.cx.run_until_parked_with_frame();
        assert!(f.cx.debug_bounds(CARD).is_none());
        assert_eq!(f.read(|p| p.listing.location.clone()), "/d/Trip photos");
        assert!(f.listing.sent().last().unwrap().contains("/d/Trip photos"));
        f.listing.say(Line::Reply(
            r#"{"t":"listed","n":0,"path":"/d/Trip photos"}"#.into(),
        ));
        f.cx.run_until_parked();
        click(&mut f, "picker-answer");
        let id = f.read(|p| p.mark_request);
        assert!(id > 0);
        assert!(f
            .checks
            .sent()
            .last()
            .unwrap()
            .contains(r#""op":"mark","path":"/d/Trip photos","directory":true"#));
        f.checks.say(Line::Reply(format!(
            r#"{{"t":"picker","id":{id},"op":"mark","ok":true,"marks":[{{"path":"/d/Trip photos","bytes":0}}],"removed":0}}"#
        )));
        f.settle(|f| f.written().is_some());
        assert_eq!(
            f.written().as_deref(),
            Some(r#"{"response":0,"uris":["file:///d/Trip%20photos"],"filter":-1}"#)
        );
    }
}

#[gpui::test]
fn file_open_has_no_button_stop_or_shortcut(cx: &mut TestAppContext) {
    for multiple in [true, false] {
        let mut f = empty(cx, &format!(r#"{{"folder":"/d","multiple":{multiple}}}"#));
        for view in ["list", "grid"] {
            f.update(|p, cx| p.set_view(view, cx));
            keys(&mut f, "ctrl-shift-n");
            assert!(f.cx.debug_bounds(BUTTON).is_none());
            assert!(f.cx.debug_bounds(CARD).is_none());
            keys(&mut f, "tab");
            assert_eq!(f.read(|p| p.chrome.focused), Some("picker-cancel"));
            keys(&mut f, "shift-tab");
        }
        assert!(f.checks.sent().is_empty());
    }
}

fn refused(f: &mut Fixture) {
    let before = f.checks.sent();
    assert!(!f.read(|p| p.can_new_folder()));
    assert!(!f.picker.read_with(&f.cx, |p, cx| p
        .focus_stops(cx)
        .contains(&p.chrome.new_folder)));
    click(f, BUTTON);
    keys(f, "ctrl-shift-n");
    assert!(f.cx.debug_bounds(CARD).is_none());
    assert_eq!(f.checks.sent(), before);
}

#[gpui::test]
fn only_idle_local_destinations_can_create(cx: &mut TestAppContext) {
    for path in [
        flea::ui_logic_picker_portal::RECENT,
        "smb://server/share",
        "",
    ] {
        let mut f = empty(cx, DIRECTORY);
        f.update(|p, cx| {
            p.listing.location = path.into();
            cx.notify();
        });
        f.cx.run_until_parked();
        refused(&mut f);
    }
    let mut f = empty(cx, DIRECTORY);
    keys(&mut f, "ctrl-shift-n enter escape");
    assert!(f.read(|p| p.chrome.folder_request.is_some()));
    refused(&mut f);
    let mut f = empty(cx, SAVE_FILES);
    click(&mut f, "picker-answer");
    assert!(f.read(|p| p.accept_state().submitting()));
    refused(&mut f);
    let mut f = empty(cx, DIRECTORY);
    f.update(|p, cx| p.backend_failed(cx));
    f.cx.run_until_parked();
    refused(&mut f);
}

#[gpui::test]
fn destination_footer_wraps_only_when_needed(cx: &mut TestAppContext) {
    for mode in [r#""directory":true"#, r#""mode":"savefiles""#] {
        let request = format!(
            r#"{{{mode},"folder":"/d","accept":"Diesen Ordner als Ziel auswählen","filters":[{{"label":"Dokumente und Tabellen","globs":["*.txt"]}}]}}"#
        );
        let mut f = empty(cx, &request);
        for width in [640., 1100.] {
            f.cx.simulate_resize(size(px(width), px(440.)));
            f.cx.run_until_parked_with_frame();
            let [folder, filter, cancel, answer] =
                [BUTTON, "picker-file-type", "picker-cancel", "picker-answer"]
                    .map(|id| f.cx.debug_bounds(id).expect(id));
            let height =
                f.cx.update(|window, cx| super::size::Size::of(window, cx).button_height());
            for rect in [folder, filter, cancel, answer] {
                assert!(
                    rect.left() >= px(14.) && rect.right() <= px(width - 14.),
                    "{rect:?}"
                );
                assert!(rect.top() >= px(0.) && rect.bottom() <= px(440.));
                assert_eq!(rect.size.height, height);
            }
            assert!(folder.right() < cancel.left() && cancel.right() < answer.left());
            assert_eq!(folder.top(), cancel.top());
            assert_eq!(cancel.top(), answer.top());
            let icon = f.cx.debug_bounds("picker-folder-icon").unwrap();
            assert_eq!(folder.center().y, icon.center().y);
            assert_eq!(icon.left() - folder.left(), px(10.));
            if width == 640. {
                assert!(filter.bottom() < folder.top());
            } else {
                assert_eq!(filter.top(), folder.top());
                assert!(folder.right() < filter.left() && filter.right() < cancel.left());
            }
            click(&mut f, "picker-file-type");
            assert!(f.cx.debug_bounds("picker-filter-menu").is_some());
            keys(&mut f, "escape");
        }
    }
}

#[gpui::test]
fn long_caller_label_keeps_both_rows_reachable_without_a_filter(cx: &mut TestAppContext) {
    let request = format!(
        r#"{{"folder":"/d","directory":true,"accept":"{}"}}"#,
        "Ziel auswählen ".repeat(12)
    );
    let mut f = empty(cx, &request);
    f.cx.simulate_resize(size(px(640.), px(440.)));
    f.cx.run_until_parked_with_frame();
    let [folder, cancel, answer] =
        [BUTTON, "picker-cancel", "picker-answer"].map(|id| f.cx.debug_bounds(id).expect(id));
    assert!(folder.bottom() < cancel.top() && cancel.right() < answer.left());
    assert!(cancel.left() >= px(14.) && answer.right() <= px(626.));
    click(&mut f, BUTTON);
    assert!(f.cx.debug_bounds(CARD).is_some());
    keys(&mut f, "escape");
    click(&mut f, "picker-answer");
    assert!(f.read(|p| p.accept_state().submitting()));
}

#[test]
fn folder_ink_and_plate_stay_legible_in_every_stock_theme() {
    use crate::palette::{color, control_ink, Theme};
    use flea::theme::ratio;
    let stock = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    for (name, text) in stock.get("palettes").unwrap().as_object().unwrap() {
        let theme = Theme::from_text(text.as_str().unwrap());
        let frame = control_ink(theme.surface, theme.muted_frame);
        let plate = super::folder_button::Plate::new(theme.surface, theme.foreground, frame);
        let mut previous = 0.;
        for (fill, border) in [
            (theme.surface, frame),
            (plate.hover, plate.active_frame),
            (plate.press, plate.active_frame),
        ] {
            let fill = color(fill).quantized();
            let ink = ratio(color(plate.ink).quantized(), fill);
            let frame = ratio(color(border).quantized(), fill);
            let depth = ratio(color(theme.surface).quantized(), fill);
            assert!(
                ink >= 7. && frame >= 3. && depth > previous,
                "{name}: ink {ink}, frame {frame}, plate {depth}"
            );
            previous = depth;
        }
    }
}

#[path = "destination_transition_tests.rs"]
mod transitions;
