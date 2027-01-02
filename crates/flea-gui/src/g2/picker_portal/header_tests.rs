//! The List header menu and the chooser's modified time preference.
use super::{
    process::Line,
    tests::fixture::{fixture, Fixture},
};
use crate::list::columns::Column;
use crate::window::settings::store::{Update, Worker};
use flea::jsondoc::Json;
use gpui::{point, px, Modifiers, MouseButton, Pixels, Point, TestAppContext};

fn answer(f: &mut Fixture, listing: u64) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":2,"v":{listing},"w":true,"path":"/d/sub"}}"#
    )));
    f.listing.say(Line::Reply(format!(r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}},{{"n":"b.txt","d":false,"s":9,"m":5,"p":33188,"i":"text-x-generic"}}]}}"#)));
    f.cx.run_until_parked_with_frame();
}

fn title(f: &mut Fixture, column: Option<Column>) -> Point<Pixels> {
    f.cx.run_until_parked_with_frame();
    f.cx.update(|_, cx| {
        let view = f.picker.read(cx).browse.listing.read(cx);
        let state = view.drawn();
        let header = &state.header.drawn;
        let cell = match column {
            Some(column) => header.layout.cell(column),
            None => crate::list::header::HeaderState::title_cell(
                &header.layout,
                &state.drawn.metrics,
                None,
                false,
            ),
        }
        .expect("a drawn title");
        point(
            header.bounds.left() + px(cell.x + cell.width / 2.),
            header.bounds.center().y,
        )
    })
}

#[path = "header_cursor_tests.rs"]
mod cursor;

#[path = "header_sort_tests.rs"]
mod sort;

fn open_modified_menu(f: &mut Fixture, label: &str) -> Point<Pixels> {
    use crate::g2::context_menus::menu::Face;

    let at = title(f, None);
    f.cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    f.cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    f.cx.run_until_parked();
    f.read(|picker| {
        let menu = picker.popup_menu.menu.borrow();
        assert!(menu.opened());
        assert_eq!(menu.face, Face::Header);
        let card = menu.card.as_ref().unwrap();
        assert_eq!(card.entries.len(), 1);
        assert_eq!(
            card.entries[0]
                .label
                .as_ref()
                .unwrap()
                .resolve(&picker.locale.catalog),
            label
        );
        assert_eq!(card.entries[0].glyph, Some("clock"));
        point(
            px(card.frame.x + card.frame.w / 2.),
            px(card.frame.y + card.frame.h / 2.),
        )
    })
}

fn drawn_modified(f: &mut Fixture) -> (f32, String) {
    f.cx.run_until_parked_with_frame();
    f.cx.update(|_, cx| {
        let state = f.picker.read(cx).browse.listing.read(cx).drawn();
        let cell = state.drawn.layout.cell(Column::Date).unwrap();
        assert_eq!(state.header.drawn.layout, state.drawn.layout);
        let row = state.visible()[0].prepared.as_ref().unwrap();
        assert_eq!(row.date.line().len, row.date_text.len());
        assert!(f32::from(row.date.line().width) <= cell.width);
        (cell.width, row.date_text.clone())
    })
}

#[gpui::test]
fn picker_header_menu_toggles_and_persists_modified_time(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    answer(&mut f, 1);
    let (writes, queue) = std::sync::mpsc::channel();
    let (updates, incoming) = async_channel::unbounded();
    f.update(|picker, cx| {
        picker.watch_settings(
            Worker {
                writes,
                updates: incoming,
            },
            cx,
        )
    });

    let sent = f.listing.sent();
    let compact = drawn_modified(&mut f);
    assert_eq!(compact.0, 80.);
    assert_eq!(compact.1.len(), 10);

    open_modified_menu(&mut f, "Show modified time");
    f.cx.simulate_keystrokes("escape");
    assert!(!f.read(|picker| picker.popup_menu.opened()));
    assert_eq!(f.exits.get(), 0, "Escape is consumed by the popup");

    open_modified_menu(&mut f, "Show modified time");
    let outside = point(px(4.), px(4.));
    f.cx.simulate_mouse_down(outside, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    assert!(!f.read(|picker| picker.popup_menu.opened()));
    assert!(
        queue.try_recv().is_err(),
        "dismissal makes no settings write"
    );

    let at = open_modified_menu(&mut f, "Show modified time");
    f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
    assert!(!f.read(|picker| picker.popup_menu.opened()));
    let (revision, patch, _) = queue.try_recv().unwrap();
    assert_eq!(
        patch,
        Json::Obj(vec![("pickerModifiedTime".into(), Json::Bool(true))])
    );

    let full = drawn_modified(&mut f);
    assert!(full.0 > compact.0);
    assert_eq!(full.1.len(), 16);
    assert_eq!(&full.1[..10], compact.1);
    assert_eq!(full.1.as_bytes()[10], b' ');
    assert_eq!(full.1.as_bytes()[13], b':');

    open_modified_menu(&mut f, "Hide modified time");
    f.cx.simulate_keystrokes("enter");
    f.cx.run_until_parked();
    assert!(!f.read(|picker| picker.popup_menu.opened()));
    let (next, patch, _) = queue.try_recv().unwrap();
    assert!(next > revision);
    assert_eq!(patch.get("pickerModifiedTime"), Some(&Json::Bool(false)));
    assert_eq!(drawn_modified(&mut f), compact);
    open_modified_menu(&mut f, "Show modified time");
    load_modified_time(&mut f, &updates, true, revision, true);
    assert!(f.read(|picker| picker.popup_menu.opened()));
    assert_eq!(drawn_modified(&mut f), compact, "older acknowledgement");
    load_modified_time(&mut f, &updates, false, next, true);
    assert!(f.read(|picker| picker.popup_menu.opened()));
    assert_eq!(drawn_modified(&mut f), compact, "newer acknowledgement");
    assert!(queue.try_recv().is_err());

    load_modified_time(&mut f, &updates, true, next, false);
    assert!(!f.read(|picker| picker.popup_menu.opened()));
    assert_eq!(
        drawn_modified(&mut f),
        full,
        "external change after acknowledgement"
    );
    assert_eq!(f.listing.sent(), sent, "the toggle reuses the held listing");
}

fn load_modified_time(
    f: &mut Fixture,
    updates: &async_channel::Sender<Update>,
    show: bool,
    through: u64,
    saved: bool,
) {
    updates
        .try_send(Update::Loaded {
            document: flea::uistate::from_file(&format!(r#"{{"pickerModifiedTime":{show}}}"#)),
            through,
            saved,
        })
        .unwrap();
    f.cx.run_until_parked();
}

#[gpui::test]
fn live_modified_time_changes_dismiss_stale_show_and_hide_commands(cx: &mut TestAppContext) {
    for (show, label, length) in [
        (true, "Show modified time", 16),
        (false, "Hide modified time", 10),
    ] {
        let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
        f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
        answer(&mut f, 1);
        let (writes, queue) = std::sync::mpsc::channel();
        let (updates, incoming) = async_channel::unbounded();
        f.update(|picker, cx| {
            picker.watch_settings(
                Worker {
                    writes,
                    updates: incoming,
                },
                cx,
            )
        });
        load_modified_time(&mut f, &updates, !show, 0, false);
        let sent = f.listing.sent();
        let old_row = open_modified_menu(&mut f, label);

        load_modified_time(&mut f, &updates, show, 0, false);
        assert!(!f.read(|picker| picker.popup_menu.opened()), "{label}");
        assert_eq!(drawn_modified(&mut f).1.len(), length);
        assert_eq!(f.listing.sent(), sent);

        if show {
            f.cx.simulate_keystrokes("enter");
        } else {
            f.cx.simulate_click(old_row, Modifiers::none());
        }
        f.update(|picker, cx| picker.set_modified_time(show, cx));
        f.cx.run_until_parked();
        assert!(queue.try_recv().is_err(), "{label} is already applied");
        assert_eq!(drawn_modified(&mut f).1.len(), length);
    }
}

#[gpui::test]
fn picker_header_menu_dismisses_on_growth_and_shrink_before_answer_band_clicks(
    cx: &mut TestAppContext,
) {
    let small = gpui::size(px(800.), px(500.));
    let large = gpui::size(px(1200.), px(800.));
    for (start, end) in [(small, large), (large, small)] {
        for button in ["picker-cancel", "picker-answer"] {
            let mut f = fixture(cx, r#"{"folder":"/d/sub","directory":true}"#, None);
            f.cx.simulate_resize(start);
            answer(&mut f, 1);
            assert!(f.read(|picker| picker.can_accept()));
            open_modified_menu(&mut f, "Show modified time");
            let old_overlay = f.cx.debug_bounds("picker-header-menu").unwrap();

            f.cx.simulate_resize(end);
            f.cx.run_until_parked_with_frame();
            let at = f.cx.debug_bounds(button).unwrap().center();
            if start == small {
                assert!(
                    !old_overlay.contains(&at),
                    "{button} in the newly exposed area"
                );
            }
            assert!(
                !f.read(|picker| picker.popup_menu.opened()),
                "{start:?} -> {end:?}"
            );
            assert!(f.written().is_none());
            assert_eq!(f.exits.get(), 0);
            assert!(f.checks.sent().is_empty());

            f.cx.simulate_click(at, Modifiers::none());
            f.cx.run_until_parked();
            if button == "picker-cancel" {
                assert_eq!(f.written().as_deref(), Some(r#"{"response":1}"#));
                assert_eq!(f.quits(), (1, 1));
            } else {
                assert!(f.read(|picker| picker.accept_state().submitting()));
            }
        }
    }
}

#[gpui::test]
fn picker_applies_modified_time_from_settings_and_drops_the_column_when_narrow(
    cx: &mut TestAppContext,
) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    answer(&mut f, 1);
    let compact = drawn_modified(&mut f);
    let on = flea::uistate::from_file(r#"{"pickerModifiedTime":true}"#);
    f.update(|picker, cx| picker.apply_settings(&on, cx));
    f.cx.run_until_parked_with_frame();
    let full = drawn_modified(&mut f);
    assert!(full.0 > compact.0);
    assert_eq!(full.1.len(), 16);

    f.cx.simulate_resize(gpui::size(px(385.), px(700.)));
    f.cx.run_until_parked_with_frame();
    f.cx.update(|_, cx| {
        let state = f.picker.read(cx).browse.listing.read(cx).drawn();
        assert_eq!(state.header.drawn.layout, state.drawn.layout);
        assert!(!state.drawn.layout.shown(Column::Date));
        assert!(state.drawn.layout.name.width > 0.);
    });

    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    let off = flea::uistate::from_file(r#"{"pickerModifiedTime":false}"#);
    f.update(|picker, cx| picker.apply_settings(&off, cx));
    f.cx.run_until_parked();
    assert_eq!(drawn_modified(&mut f), compact);
}
