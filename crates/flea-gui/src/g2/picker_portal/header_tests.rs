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
fn picker_large_save_keeps_the_stamp_and_sorted_title_whole_until_the_column_drops() {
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
            assert_eq!(row.date_text.len(), 16, "Picker dates keep the time");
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
