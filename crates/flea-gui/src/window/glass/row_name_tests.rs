//! The painted name inks of every view, over every stock palette, on Solid and on glass.
use super::{Rows, HEIGHT, MARKED, WIDTH};
use crate::{
    bfx_cols_tests::{frame, Painted},
    controls::cursor_wash,
    list::bench::{held, real_cx},
    palette::{color, Theme},
    window::{
        glass::{self, producers, Inputs},
        glass_tests::contrast_controls::{palettes, STOCK_PALETTE_COUNT},
        startup::View,
    },
};
use flea::{protocol::RowFacts, theme::ratio};
use gpui::{px, size, AppContext, Hsla, TestAppContext, WindowBackgroundAppearance, WindowHandle};

const LINK: usize = 2;
// The shared fixture hovers row 3 and lifts row 4.
const PROGRAM: usize = 5;
const ROWS: usize = 6;
const TEXT: f64 = 4.5;

fn rows(view: View) -> Rows {
    let row = |name: &str, mode| RowFacts {
        name: name.into(),
        mode,
        real_modes: true,
        ..Default::default()
    };
    let mut rows = Rows::new(view);
    rows.drop_cue = false;
    rows.held = held(vec![
        row("cursor", 0o100644),
        row("marked", 0o100644),
        RowFacts {
            link: Some("/srv/target".into()),
            ..row("link", 0o120777)
        },
        row("hovered", 0o100644),
        row("lifted", 0o100644),
        row("run", 0o100755),
    ]);
    rows
}

/// Every drawn line's ink by row: the name first, then the other cells left to right.
fn inks(view: View, mut lines: Vec<Painted>) -> Vec<Vec<Hsla>> {
    lines.retain(|line| line.ink.is_some() && line.bounds.size.width > px(0.));
    let middle = |line: &Painted| f32::from(line.bounds.center().y).round();
    lines.sort_by(|a, b| {
        let near = (middle(a) - middle(b)).abs() < 4.;
        let by_row = middle(a).total_cmp(&middle(b));
        let by_x = f32::from(a.bounds.left()).total_cmp(&f32::from(b.bounds.left()));
        if near {
            by_x
        } else {
            by_row
        }
    });
    let mut rows: Vec<(f32, Vec<Hsla>)> = Vec::new();
    for line in &lines {
        let ink = line.ink.unwrap();
        match rows.last_mut() {
            Some((at, inks)) if view != View::Grid && (middle(line) - *at).abs() < 4. => {
                inks.push(ink);
            }
            _ => rows.push((middle(line), vec![ink])),
        }
    }
    rows.into_iter().map(|(_, inks)| inks).collect()
}

fn paint(
    cx: &mut TestAppContext,
    handle: WindowHandle<Rows>,
    (appearance, cursor): (WindowBackgroundAppearance, usize),
) -> Vec<Vec<Hsla>> {
    let view = handle
        .update(cx, |rows, window, cx| {
            glass::mount(window, appearance, cx);
            rows.cursor = cursor;
            rows.view
        })
        .unwrap();
    inks(view, frame(cx, handle))
}

#[test]
fn stock_names_read_over_their_row_and_never_below_its_date() {
    use WindowBackgroundAppearance::{Opaque, Transparent};

    let mut cx = real_cx();
    let stock = palettes();
    let themes = stock.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(themes.len(), STOCK_PALETTE_COUNT);
    cx.update(|cx| cx.set_global(Theme::default()));
    for view in [View::List, View::Columns, View::Grid] {
        let handle = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, _| rows(view));
        for (name, text) in themes {
            let text = text.as_str().unwrap();
            let theme = Theme {
                glass: Inputs::resolve(text, "", "", false, true),
                ..Theme::from_text(text)
            };
            cx.update(|cx| cx.set_global(theme));
            for appearance in [Opaque, Transparent] {
                let label = format!("{name} {view:?} {appearance:?}");
                let lines = paint(&mut cx, handle, (appearance, 0));
                let marked = paint(&mut cx, handle, (appearance, MARKED));
                let (plane, plate, lifted) = cx
                    .update_window(handle.into(), |_, window, cx| {
                        let listing = producers::Producer::Listing;
                        (
                            producers::color(listing, theme.background, window, cx),
                            super::selection(theme, window, cx).fill,
                            producers::chrome_theme(window, cx),
                        )
                    })
                    .unwrap();
                let on = |ink: Hsla, wash: Hsla| {
                    crate::palette::BLURRED_LIMITS
                        .map(|backdrop| {
                            let ground = color(plane).over(backdrop).quantized();
                            let ground = color(wash).over(ground).quantized();
                            ratio(color(ink).over(ground).quantized(), ground)
                        })
                        .into_iter()
                        .fold(f64::INFINITY, f64::min)
                };
                let clear = theme.foreground.opacity(0.);
                assert_eq!(lines.len(), ROWS, "{label}: every row draws");
                for (role, row, wash) in [
                    ("cursor", &lines[0], cursor_wash(theme.foreground, true)),
                    ("marked", &lines[MARKED], plate),
                    ("marked cursor", &marked[MARKED], plate),
                    ("program", &lines[PROGRAM], clear),
                    ("link", &lines[LINK], clear),
                ] {
                    let drawn = on(row[0], wash);
                    assert!(drawn >= TEXT, "{label} {role}: {drawn:.3}");
                    if matches!(role, "program" | "link") {
                        continue;
                    }
                    for &other in &row[1..] {
                        let date = on(other, wash);
                        assert!(drawn >= date, "{label} {role}: {drawn:.3} < {date:.3}");
                    }
                }
                // Columns keeps one name ink; its link and program marks tell them apart.
                let (link, program) = if view == View::Columns {
                    (lifted.foreground, lifted.foreground)
                } else {
                    (lifted.symlink, lifted.executable)
                };
                assert_eq!(lines[LINK][0], link, "{label}: link ink");
                assert_eq!(lines[PROGRAM][0], program, "{label}: program ink");
                if view == View::List {
                    assert_eq!(lines[LINK][1], lifted.metadata, "{label}: target ink");
                }
            }
        }
        handle
            .update(&mut cx, |_, window, _| window.remove_window())
            .unwrap();
    }
}

#[test]
fn a_selected_link_keeps_a_quieter_readable_target() {
    let mut cx = real_cx();
    let stock = palettes();
    let handle = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, _| {
        let mut rows = rows(View::List);
        let mut facts = rows.held.rows.clone();
        facts.swap(MARKED, LINK);
        rows.held = held(facts);
        rows
    });
    for (name, text) in stock.get("palettes").unwrap().as_object().unwrap() {
        let theme = Theme::from_text(text.as_str().unwrap());
        cx.update(|cx| cx.set_global(theme));
        let opaque = WindowBackgroundAppearance::Opaque;
        let row = paint(&mut cx, handle, (opaque, 0)).swap_remove(MARKED);
        let fill = cx
            .update_window(handle.into(), |_, window, cx| {
                super::selection(theme, window, cx).fill
            })
            .unwrap();
        let ground = color(fill).over(color(theme.background)).quantized();
        let [link, target] =
            [row[0], row[1]].map(|ink| ratio(color(ink).over(ground).quantized(), ground));
        assert!(target >= TEXT, "{name}: {target:.3}");
        assert!(target < link, "{name}: {target:.3} is not below {link:.3}");
    }
}
