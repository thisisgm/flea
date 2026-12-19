//! EY-269: a tap on a List column title re-sorts the chooser and moves the header's mark, as v0.3.12's PickerHeader does.
use super::ipc::PickerGeometry;
use super::{
    process::Line,
    tests::fixture::{fixture, Fixture},
};
use crate::list::columns::Column;
use gpui::{point, px, Modifiers, MouseButton, Pixels, Point, TestAppContext};

fn answer(f: &mut Fixture, listing: u64) {
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":2,"v":{listing},"w":true,"path":"/d/sub"}}"#
    )));
    f.listing.say(Line::Reply(format!(r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{{"n":"a.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}},{{"n":"b.txt","d":false,"s":9,"m":5,"p":33188,"i":"text-x-generic"}}]}}"#)));
    f.cx.run_until_parked();
}

fn title(f: &mut Fixture, column: Option<Column>) -> Point<Pixels> {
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

fn tap(f: &mut Fixture, column: Option<Column>) -> (String, &'static str, bool) {
    let from = f.listing.sent().len();
    let at = title(f, column);
    f.cx.simulate_click(at, Modifiers::none());
    f.cx.run_until_parked();
    let line = f.listing.sent()[from..]
        .iter()
        .rev()
        .find(|line| line.contains(r#""c":"list""#))
        .cloned()
        .unwrap_or_default();
    let order = f.update(|picker, cx| picker.browse.listing.read(cx).drawn().view.order);
    (line, order.key, order.desc)
}

#[gpui::test]
fn picker_gm_title_taps_sort_name_size_and_date(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    answer(&mut f, 1);
    let titles = f.cx.update(|_, cx| {
        let picker = f.picker.read(cx);
        super::geometry::Live { picker, cx }.controls()
    });
    for title in [r#""Name""#, r#""Size""#, r#""Modified""#] {
        assert!(
            titles.contains(title),
            "{title} is a drawn control: {titles}"
        );
    }
    let (line, key, desc) = tap(&mut f, Some(Column::Size));
    assert!(
        line.contains(r#""by":"size","desc":true"#),
        "Size sorts descending: {line}"
    );
    assert_eq!((key, desc), ("size", true), "the header marks Size");
    answer(&mut f, 2);
    let (line, key, desc) = tap(&mut f, Some(Column::Size));
    assert!(
        line.contains(r#""by":"size","desc":false"#),
        "Size again reverses: {line}"
    );
    assert_eq!((key, desc), ("size", false));
    answer(&mut f, 3);
    let (line, key, desc) = tap(&mut f, Some(Column::Date));
    assert!(
        line.contains(r#""by":"mtime","desc":true"#),
        "Modified sorts descending: {line}"
    );
    assert_eq!((key, desc), ("mtime", true));
    answer(&mut f, 4);
    let (line, key, desc) = tap(&mut f, None);
    assert!(
        line.contains(r#""c":"list""#) && !line.contains(r#""by":"#),
        "Name lists on the default order: {line}"
    );
    assert_eq!((key, desc), ("name", false));
    answer(&mut f, 5);
    f.update(|picker, cx| picker.move_cursor(1, cx));
    let (from, at) = (f.listing.sent().len(), title(&mut f, Some(Column::Size)));
    f.cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        1,
        "a title press never moves the cursor"
    );
    assert_eq!(
        f.listing.sent().len(),
        from,
        "a title sorts on its release, not its press"
    );
    f.cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
    assert!(
        f.listing.sent()[from..]
            .iter()
            .any(|line| line.contains(r#""by":"size""#)),
        "the release sorts"
    );
    assert_eq!(
        f.read(|picker| picker.listing.cursor),
        0,
        "the release re-lists from the first row, as v0.3.12's clearListing does"
    );
}

#[test]
fn picker_large_save_keeps_the_day_and_sorted_title_whole_until_the_column_drops() {
    use crate::list::bench::{bench_typeface, real_cx};
    use std::borrow::Cow;

    let mut app = real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![
                Cow::Borrowed(
                    include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
                ),
                Cow::Borrowed(
                    include_bytes!("../../../tests/fonts/JetBrainsMono-Bold.ttf").as_slice(),
                ),
            ])
            .unwrap();
        cx.set_global(bench_typeface().at_base(20));
        cx.set_global(crate::presentation::Fonts::from_sources(
            "[font]\nbase-size=20",
            "",
            "JetBrains Mono".into(),
        ));
    });
    let mut f = fixture(
        &mut app,
        r#"{"mode":"save","folder":"/d/sub","name":"report.pdf"}"#,
        None,
    );
    f.cx.simulate_resize(gpui::size(px(900.), px(700.)));
    answer(&mut f, 1);
    let picker = f.picker.clone();
    f.cx.update(|_, cx| {
        let path = picker.read(cx).browse.path_view(cx);
        let paint = path.read(cx).paint.borrow();
        let bounds = paint.area.expect("mounted large path");
        let frame = crate::path::field::frame(bounds);
        assert!(f32::from(frame.size.height) >= paint.scale().caret + 2.);
    });
    let listing = f.read(|picker| picker.browse.listing.clone());
    for sorted in [false, true] {
        if sorted {
            assert_eq!(tap(&mut f, Some(Column::Date)).1, "mtime");
            answer(&mut f, 2);
        }
        f.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let state = listing.read(cx).drawn();
            assert_eq!(state.typeface.body, px(20.));
            assert_eq!(state.header.drawn.layout, state.drawn.layout);
            let cell = state.drawn.layout.cell(Column::Date).unwrap();
            let row = state.visible()[0].prepared.as_ref().unwrap();
            assert_eq!(row.date_text.len(), 10);
            let date_width = crate::g2::status_feedback::caption::measure(
                row.date_text.clone().into(),
                state.typeface.font.clone(),
                state.typeface.caption,
                px(0.),
                window,
            );
            assert!((f32::from(row.date.line().width) - date_width).abs() < 0.5);
            assert!(date_width <= cell.width);
            let mut label = state.view.words.modified.clone();
            if sorted {
                label = crate::navigation::sort::title(&label, false);
            }
            let whole = crate::g2::status_feedback::caption::measure(
                label.into(),
                state.typeface.font.clone().bold(),
                state.typeface.caption,
                px(0.),
                window,
            );
            let span = state.header.title_span(Some(Column::Date), cell);
            assert!((span.width - whole).abs() < 0.5);
        });
    }
    f.cx.simulate_resize(gpui::size(px(530.), px(700.)));
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let state = listing.read(cx).drawn();
        assert_eq!(state.header.drawn.layout, state.drawn.layout);
        assert!(!state.drawn.layout.shown(Column::Date));
        assert!(state.drawn.layout.name.width > 0.);
    });
}

#[gpui::test]
fn active_search_blocks_sort_keys_and_column_titles(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    answer(&mut f, 1);
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.simulate_input("a");
    f.cx.simulate_keystrokes("enter");
    let from = f.listing.sent().len();
    let (_, key, desc) = tap(&mut f, Some(Column::Size));
    f.cx.simulate_keystrokes("s shift-s");
    assert_eq!((key, desc), ("name", false));
    assert_eq!(f.listing.sent().len(), from);
    assert!(f.read(|picker| picker.search.owner.active()));
}

#[gpui::test]
fn recent_header_does_not_close_a_standing_filter(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    f.update(|picker, cx| picker.open_folder("flea:recent", cx));
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":1,"path":"/","listing":1,"pickerGen":2}"#.into(),
    ));
    f.listing.say(Line::Reply(
        r#"{"t":"rows","start":0,"rows":[{"n":"a.txt","d":false}],"listing":1}"#.into(),
    ));
    f.cx.run_until_parked();
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| picker.find_start(window, cx));
    });
    assert!(f.read(|picker| picker.find.owner.up()));
    tap(&mut f, None);
    assert!(f.read(|picker| picker.find.owner.up()));
}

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
    use crate::window::settings::store::Worker;
    use flea::jsondoc::Json;

    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    answer(&mut f, 1);
    let (writes, queue) = std::sync::mpsc::channel();
    let (_updates, incoming) = async_channel::unbounded();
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
    assert_eq!(f.listing.sent(), sent, "the toggle reuses the held listing");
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
    f.cx.run_until_parked();
    let full = drawn_modified(&mut f);
    assert!(full.0 > compact.0);
    assert_eq!(full.1.len(), 16);

    f.cx.simulate_resize(gpui::size(px(385.), px(700.)));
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
