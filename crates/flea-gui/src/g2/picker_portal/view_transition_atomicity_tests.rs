//! Layer 4 `view-transition` gate for the file chooser: its bands never share a pixel, whatever stands open in it.
use super::{
    process::Line,
    tests::fixture::{fixture, Fixture},
    Picker,
};
use crate::{list::Typeface, path::suggestions::Suggestion, presentation::Fonts};
use gpui::{px, size, Bounds, Pixels, TestAppContext};

const SIZES: [(f32, f32); 3] = [(560., 720.), (900., 700.), (1280., 800.)];
const BUTTONS: [&str; 6] = [
    "picker-back",
    "picker-up",
    "picker-search",
    "picker-filter",
    "picker-list",
    "picker-grid-view",
];
const REQUESTS: [(&str, &str); 3] = [
    (
        "open",
        r#"{"folder":"/d","filters":[{"label":"Text files","globs":["*.txt"]}]}"#,
    ),
    (
        "save",
        r#"{"title":"Save File","mode":"save","folder":"/d","name":"notes.txt","filters":[{"label":"Text files","globs":["*.txt"]}]}"#,
    ),
    ("folder", r#"{"mode":"folder","folder":"/d"}"#),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Plain,
    Filter,
    Search,
    Path,
    SaveLine,
}

fn draw(f: &mut Fixture) {
    for _ in 0..2 {
        f.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        f.cx.run_until_parked();
    }
}

fn text(f: &mut Fixture, base: u32) {
    f.cx.update(|_, cx| {
        cx.set_global(Fonts::from_sources("", "", "monospace".into()));
        cx.set_global(Typeface::omarchy_default().at_base(base));
    });
    draw(f);
}

fn opened<'a>(cx: &'a mut TestAppContext, request: &str, state: State) -> Fixture<'a> {
    let mut f = fixture(cx, request, None);
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":2,"v":1,"w":true,"path":"/d"}"#.into(),
    ));
    f.listing.say(Line::Reply(r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"notes.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"},{"n":"todo.txt","d":false,"s":3,"m":0,"p":33188,"i":"text-x-generic"}]}"#.into()));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    match state {
        State::Plain => {}
        State::Filter => f.cx.simulate_keystrokes("/"),
        State::Search => f.cx.simulate_keystrokes("ctrl-f"),
        State::Path => {
            let path = f.read(|picker| picker.browse.path.clone());
            let view = f.cx.update(|_, cx| path.read(cx).path());
            view.update_in(f.cx, |view, window, cx| {
                view.open(window, cx);
                view.jump.entries = vec![Suggestion::default(); 20];
                cx.notify();
            });
        }
        State::SaveLine => {
            f.update(|picker, cx| {
                picker.listing.location = "/d".into();
                picker.listing.save_name = "notes.txt".into();
                picker.invalidate_save(cx);
            });
            f.checks.say(Line::Reply(
                r#"{"t":"picker","id":1,"op":"save","ok":true,"review":1,"path":"/d/notes.txt","collision":true}"#.into(),
            ));
            f.settle(|f| f.read(|picker| picker.accept_state().save_ready()));
            f.update(|picker, cx| picker.accept(cx));
        }
    }
    f.cx.run_until_parked();
    f
}

fn overlap(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let both = a.intersect(&b).size;
    f32::from(both.width).max(0.) * f32::from(both.height).max(0.)
}

/// The bands this frame drew, in the order they stand down the window beside the rail.
fn bands(f: &mut Fixture) -> Vec<(&'static str, Bounds<Pixels>)> {
    let search = f.read(|picker| picker.search.owner.active());
    let filter = f.read(|picker| picker.find.owner.up());
    let save_line = f.read(Picker::save_status).is_some();
    [
        ("picker-title-band", true),
        ("picker-path-slot", true),
        ("pk2-header", !search),
        ("picker-search-strip", search),
        ("pk2-listing", !filter),
        ("picker-filter-row", true),
        ("picker-leading-row", true),
        ("picker-save-line", save_line),
        ("picker-answers-band", true),
        ("picker-status-band", true),
    ]
    .into_iter()
    .filter(|(_, shown)| *shown)
    .filter_map(|(id, _)| Some((id, f.cx.debug_bounds(id)?)))
    .collect()
}

fn assert_bands(f: &mut Fixture, window: (f32, f32), at: &str) {
    let mut bands = bands(f);
    if f.read(|picker| picker.find.owner.up()) {
        let strip = f.read(|picker| picker.find.drawn.borrow().bounds);
        bands.push(("filter strip", strip.expect("the filter strip")));
    }
    for (index, (name, a)) in bands.iter().enumerate() {
        for (other, b) in &bands[index + 1..] {
            assert_eq!(overlap(*a, *b), 0., "{at}: {name} {a:?} over {other} {b:?}");
        }
        assert!(
            a.top() >= px(0.) && a.bottom() <= px(window.1 + 0.01),
            "{at}: {name} {a:?} leaves the window"
        );
        assert!(
            a.left() >= px(0.) && a.right() <= px(window.0 + 0.01),
            "{at}: {name} {a:?} leaves the window"
        );
    }
}

/// Where the bands under the listing begin: the first of the stacked rows, the save line or the answers.
fn foot(f: &mut Fixture) -> f32 {
    bands(f)
        .iter()
        .filter(|(id, _)| {
            matches!(
                *id,
                "picker-filter-row"
                    | "picker-leading-row"
                    | "picker-save-line"
                    | "picker-answers-band"
                    | "picker-status-band"
            )
        })
        .map(|(_, band)| f32::from(band.top()))
        .fold(f32::MAX, f32::min)
}

fn walk(cx: &mut TestAppContext, states: &[State]) {
    for (mode, request) in REQUESTS {
        for &state in states {
            if state == State::SaveLine && mode != "save" {
                continue;
            }
            let mut cx = cx.clone();
            let mut f = opened(&mut cx, request, state);
            for window in SIZES {
                f.cx.simulate_resize(size(px(window.0), px(window.1)));
                for base in 9..=20 {
                    text(&mut f, base);
                    let at = format!("{mode} {state:?} {window:?} text {base}");
                    assert_bands(&mut f, window, &at);
                    if state == State::Search {
                        assert!(f.read(|picker| picker.search.owner.active()), "{at}");
                    }
                    if state == State::SaveLine {
                        assert!(f.cx.debug_bounds("picker-save-line").is_some(), "{at}");
                    }
                }
            }
        }
    }
}

#[gpui::test]
fn the_choosers_bands_stay_apart_at_rest(cx: &mut TestAppContext) {
    walk(cx, &[State::Plain, State::SaveLine]);
}

#[gpui::test]
fn the_choosers_bands_stay_apart_under_filter_and_search(cx: &mut TestAppContext) {
    walk(cx, &[State::Filter, State::Search]);
}

/// Negative control 11: the folder jump ends above the answers in every mode, save line and stacked rows included.
#[gpui::test]
fn control_11_the_path_popup_clears_the_answers(cx: &mut TestAppContext) {
    for (mode, request) in REQUESTS {
        let mut cx = cx.clone();
        let mut f = opened(&mut cx, request, State::Path);
        for window in SIZES {
            f.cx.simulate_resize(size(px(window.0), px(window.1)));
            for base in 9..=20 {
                text(&mut f, base);
                let path = f.read(|picker| picker.browse.path.clone());
                let popup = f.cx.update(|_, cx| {
                    let view = path.read(cx).path();
                    let popup = view.read(cx).paint.borrow().popup;
                    popup.expect("the popup is drawn")
                });
                let foot = foot(&mut f);
                let slot = f.cx.debug_bounds("picker-path-slot").expect("the path bar");
                let at = format!("{mode} {window:?} text {base}");
                assert!(
                    popup.y + popup.height <= foot,
                    "{at}: the popup ends at {} and the answers start at {foot}",
                    popup.y + popup.height
                );
                assert!(
                    popup.y + 0.01 >= f32::from(slot.top()),
                    "{at}: the popup starts at {} above its field",
                    popup.y
                );
                assert_bands(&mut f, window, &at);
            }
        }
    }
}

/// Negative control 12: every toolbar button is at least 24 px wide.
#[gpui::test]
fn control_12_the_toolbar_keeps_the_hit_floor(cx: &mut TestAppContext) {
    let mut f = opened(cx, REQUESTS[0].1, State::Plain);
    for window in SIZES {
        f.cx.simulate_resize(size(px(window.0), px(window.1)));
        for base in 9..=20 {
            text(&mut f, base);
            for id in BUTTONS {
                let button = f.cx.debug_bounds(id).expect(id);
                assert!(
                    f32::from(button.size.width) >= 24.,
                    "{window:?} text {base}: {id} is {:?} wide",
                    button.size.width
                );
            }
        }
    }
}

/// The save line is measured for the jump list under the path alone, so a frame without that list leaves it be.
#[gpui::test]
fn a_closed_jump_list_costs_no_save_line_measure(cx: &mut TestAppContext) {
    let mut f = opened(cx, REQUESTS[1].1, State::SaveLine);
    text(&mut f, 14);
    let path = f.read(|picker| picker.browse.path.clone());
    let view = f.cx.update(|_, cx| path.read(cx).path());
    // A frame that measures writes the clearance again.
    view.update(f.cx, |view, _| view.clearance = -1.);
    draw(&mut f);
    assert!(f.cx.debug_bounds("picker-save-line").is_some());
    assert_eq!(view.read_with(f.cx, |view, _| view.clearance), -1.);
    view.update_in(f.cx, |view, window, cx| {
        view.open(window, cx);
        view.jump.entries = vec![Suggestion::default(); 20];
        cx.notify();
    });
    draw(&mut f);
    let clearance = view.read_with(f.cx, |view, _| view.clearance);
    let foot = foot(&mut f);
    let height =
        f.cx.update(|window, _| f32::from(window.viewport_size().height));
    assert_eq!(clearance, height - foot, "the open list clears every band");
}
