// The strip's geometry from the board, and a real frame: one shaping per change, nothing allocated on a still frame.
use super::strip::{
    layout, Palette, StripElement, StripState, Words, CARET_GAP, CARET_W, GAP, MARK, PAD_X,
};
use crate::list::bench::{allocations, bench_typeface, real_cx};
use crate::list::Palette as ListPalette;
use crate::palette::Theme;
use gpui::{
    div, point, prelude::*, px, size, Context, Hsla, IntoElement, Render, TestAppContext, Window,
    WindowBackgroundAppearance, WindowHandle,
};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    static PAINTED_INKS: RefCell<Option<Vec<Hsla>>> = const { RefCell::new(None) };
}

pub(super) fn record_ink(ink: Hsla) {
    PAINTED_INKS.with_borrow_mut(|inks| {
        if let Some(inks) = inks {
            inks.push(ink);
        }
    });
}

#[test]
fn the_strip_lays_out_left_to_right_and_the_scope_gives_way_first() {
    let wide = layout(800., 40., 120., 60., 70.);
    assert_eq!((wide.mark_x, wide.query_x), (PAD_X, PAD_X + MARK + GAP));
    assert_eq!(wide.caret_x, wide.query_x + 40. + CARET_GAP);
    assert_eq!(wide.scope_x, wide.caret_x + CARET_W + GAP);
    assert_eq!(
        (wide.scope_w, wide.note_x),
        (120., wide.scope_x + 120. + GAP)
    );
    assert_eq!(wide.way_x, 800. - PAD_X - 70.);
    // A narrow strip cuts the scope down to what is left beside the count and the way out, never below zero.
    let narrow = layout(300., 40., 120., 60., 70.);
    assert_eq!(
        narrow.scope_w,
        (narrow.way_x - narrow.scope_x - 60. - 2. * GAP).max(0.)
    );
    assert!(narrow.scope_w < 120.);
    assert_eq!(layout(120., 40., 120., 60., 70.).scope_w, 0.);
}

struct View {
    words: Rc<Words>,
    state: Rc<RefCell<StripState>>,
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let list = ListPalette::inherited(&window.text_style(), theme);
        let palette = Palette::from_list(&list);
        div().size_full().child(StripElement::new(
            Rc::clone(&self.words),
            palette,
            Rc::clone(&self.state),
        ))
    }
}

fn open(
    cx: &mut TestAppContext,
    words: Words,
    width: f32,
) -> (WindowHandle<View>, Rc<RefCell<StripState>>) {
    let state = Rc::new(RefCell::new(StripState::new(bench_typeface())));
    let held = Rc::clone(&state);
    let window = cx.open_window(size(px(width), px(super::strip::HEIGHT)), |_, _| View {
        words: Rc::new(words),
        state: held,
    });
    (window, state)
}

fn frame(cx: &mut TestAppContext, window: WindowHandle<View>, words: Option<Words>) {
    if let Some(words) = words {
        window
            .update(cx, |view, _, _| view.words = Rc::new(words))
            .expect("the strip window is open");
    }
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx);
    })
    .expect("the strip window is open");
}

fn words(query: &str, scope: &str) -> Words {
    Words {
        tag_chip: None,
        query: query.into(),
        scope: scope.into(),
        note: "9 found".into(),
        count: "9".into(),
        way_out: "esc returns".into(),
        typing: true,
    }
}

#[test]
fn a_still_strip_shapes_once_and_a_key_reshapes_once() {
    let mut cx = real_cx();
    let (window, state) = open(&mut cx, words("rep", "in ~/Work"), 900.);
    for _ in 0..3 {
        frame(&mut cx, window, None);
    }
    assert_eq!(state.borrow().shapings, 1);
    let heap = allocations();
    for _ in 0..10 {
        frame(&mut cx, window, None);
    }
    let still = allocations() - heap;
    assert_eq!(
        state.borrow().shapings,
        1,
        "a still frame reshaped the strip"
    );
    frame(&mut cx, window, Some(words("repo", "in ~/Work")));
    frame(&mut cx, window, None);
    assert_eq!(state.borrow().shapings, 2);
    let heap = allocations();
    for _ in 0..10 {
        frame(&mut cx, window, None);
    }
    assert_eq!(
        allocations() - heap,
        still,
        "the strip's own paint allocated"
    );
}

#[test]
fn a_narrow_strip_keeps_the_scopes_tail_behind_an_ellipsis() {
    let mut cx = real_cx();
    let scope = "in ~/Work/clients/northwind/reports/quarterly";
    let (window, state) = open(&mut cx, words("q", scope), 330.);
    frame(&mut cx, window, None);
    let state = state.borrow();
    let prepared = state.prepared.as_ref().expect("the strip shaped");
    assert!(
        prepared.scope_text.starts_with('\u{2026}'),
        "{}",
        prepared.scope_text
    );
    assert!(scope.ends_with(&prepared.scope_text['\u{2026}'.len_utf8()..]));
    assert!(f32::from(prepared.scope.line().width) <= prepared.boxes.scope_w + 0.5);
    let mut wide_cx = real_cx();
    let (window, state) = open(&mut wide_cx, words("q", scope), 1200.);
    frame(&mut wide_cx, window, None);
    assert_eq!(
        state
            .borrow()
            .prepared
            .as_ref()
            .expect("the strip shaped")
            .scope_text,
        scope
    );
}

#[test]
fn search_strip_preserves_opaque_ground_and_lifts_glassy_inks() {
    use super::strip::RULE_OPACITY;
    use crate::window::glass::{mount, producers, test_glassy, Inputs};

    let colors = "background='#1a1b26'\nforeground='#838bb1'\naccent='#7aa2f7'";
    let mut cx = real_cx();
    let (handle, state) = open(&mut cx, words("report", "in ~/Work"), 900.);
    for glassy in [false, true] {
        let theme = handle
            .update(&mut cx, |_, window, cx| {
                if glassy {
                    test_glassy(window, cx, colors)
                } else {
                    let mut theme = Theme::from_text(colors);
                    theme.glass = Inputs::resolve(colors, "", "", true, false);
                    mount(window, WindowBackgroundAppearance::Opaque, cx);
                    cx.set_global(theme);
                    theme
                }
            })
            .unwrap();
        PAINTED_INKS.set(Some(Vec::new()));
        frame(&mut cx, handle, None);
        let inks = PAINTED_INKS.take().unwrap();
        handle
            .update(&mut cx, |_, window, cx| {
                let foreground = producers::text_ink(theme.foreground, window, cx);
                let muted = producers::text_ink(theme.muted, window, cx);
                assert_eq!(inks, [foreground, muted, muted, muted]);
                assert_eq!(foreground != theme.foreground, glassy);
                assert_eq!(muted != theme.muted, glassy);

                let colors =
                    crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
                let strip = state.borrow().bounds.expect("the Search strip");
                let scale = window.scale_factor();
                let quads = window.painted_quads();
                let at = |y| point(strip.left() + px(500.), y).scale(scale);
                for (y, hairline) in [
                    (strip.top() + px(0.5), false),
                    (strip.bottom() - px(0.5), true),
                ] {
                    let expected: Vec<_> = (!glassy)
                        .then_some(theme.background)
                        .into_iter()
                        .chain([colors.field_focus])
                        .chain(hairline.then(|| theme.foreground.opacity(RULE_OPACITY)))
                        .collect();
                    let at = at(y);
                    let painted: Vec<_> = quads
                        .iter()
                        .filter(|quad| {
                            quad.bounds.contains(&at) && quad.content_mask.bounds.contains(&at)
                        })
                        .filter_map(|quad| quad.background.as_solid())
                        .collect();
                    assert_eq!(
                        painted, expected,
                        "Search strip at y={y:?}, glassy={glassy}"
                    );
                }
            })
            .unwrap();
    }
}

#[gpui::test]
fn long_tag_chip_elides_cleanly_inside_narrow_strip_without_overlapping_note(
    cx: &mut TestAppContext,
) {
    let words = Words {
        query: "tag:Red".into(),
        tag_chip: Some(flea::ui_logic_rail_places::tagnames::SearchTagChip {
            slot: 0,
            label: "VeryLongCustomTagName".repeat(3),
            rest: "extra terms".into(),
        }),
        scope: "Home".into(),
        note: "12 items".into(),
        count: "12".into(),
        way_out: "Esc".into(),
        typing: false,
    };
    let (window, state) = open(cx, words, 420.);
    frame(cx, window, None);
    let state = state.borrow();
    let prepared = state.prepared.as_ref().expect("strip prepared");
    let note_w = f32::from(prepared.note.line().width);
    assert!(
        prepared.boxes.note_x + note_w + GAP <= prepared.boxes.way_x + 0.5,
        "note must not collide with way_out: note_x={} note_w={} way_x={}",
        prepared.boxes.note_x,
        note_w,
        prepared.boxes.way_x,
    );
    assert!(
        prepared.boxes.caret_x < prepared.boxes.note_x,
        "chip end must stay left of note: caret_x={} note_x={}",
        prepared.boxes.caret_x,
        prepared.boxes.note_x,
    );
}

#[test]
fn a_long_query_gives_way_before_the_count_and_the_way_out_stay_clear() {
    for width in [150., 237., 300., 390., 560.] {
        for query in [0., 40., 400.] {
            for note in [0., 60., 220.] {
                let boxes = layout(width, query, 120., note, 70.);
                let at = format!("{width} {query} {note}: {boxes:?}");
                assert!(boxes.query_w <= query && boxes.note_w <= note, "{at}");
                assert!(boxes.scope_w >= 0. && boxes.note_w >= 0., "{at}");
                assert!(boxes.way_x + boxes.way_w <= width - PAD_X + 0.01, "{at}");
                if boxes.note_w > 0. {
                    let end = boxes.note_x + boxes.note_w + GAP;
                    assert!(end <= boxes.way_x + 0.01, "{at}");
                }
                assert!(boxes.caret_x + CARET_W + GAP <= boxes.way_x + 0.01, "{at}");
                if query > 0. && width >= 300. {
                    assert!(boxes.query_w >= query.min(52.), "{at}");
                }
            }
        }
    }
}

#[test]
fn a_long_query_at_the_smallest_window_paints_inside_its_own_box() {
    let mut cx = real_cx();
    let query = "a query much longer than the smallest pane can ever hold";
    let (window, state) = open(&mut cx, words(query, "in ~/Work"), 340.);
    frame(&mut cx, window, None);
    let state = state.borrow();
    let prepared = state.prepared.as_ref().expect("the strip shaped");
    let boxes = prepared.boxes;
    assert!(boxes.query_w < f32::from(prepared.query.line().width));
    assert!(boxes.query_x + boxes.query_w < boxes.note_x);
    let note = f32::from(prepared.note.line().width);
    assert!(boxes.note_x + note + GAP <= boxes.way_x + 0.5);
}
