use super::*;
use crate::grid::{
    captions::tests::KHMER,
    element::{Decor, GridElement, GridState, Overlay, Plain},
    geometry::{Density, Metrics},
    tile, GridView,
};
use flea::protocol::RowFacts;
use gpui::{prelude::*, px, Context, Render};
use std::{cell::RefCell, rc::Rc};

const SIZE: f32 = 13.;
const BOARD: f32 = 12. * 15. / 11.;

fn with_tile(name: &str, per_line: usize, check: impl FnOnce(&Tile, f32)) {
    let mut cx = crate::list::bench::real_cx();
    let handle = cx.add_empty_window();
    handle.update(|window, _| {
        let shaping = Shaping {
            listing: 1,
            font: gpui::font("JetBrains Mono"),
            size: px(SIZE),
            scale: window.scale_factor(),
        };
        let row = RowFacts {
            name: name.into(),
            ..Default::default()
        };
        let text = window.text_system();
        let font = text.resolve_font(&shaping.font);
        let advance = text.advance(font, shaping.size, '0').unwrap().width;
        let tile = tile::prepare(&row, per_line, 2, &shaping, window);
        check(&tile, f32::from(advance));
    });
}

#[test]
fn issue_805_shaped_khmer_lines_stay_inside_their_label() {
    for name in KHMER {
        for per_line in [10, 13, 16, 24] {
            with_tile(name, per_line, |tile, advance| {
                assert!(tile.tall && tile.lines.len() <= 2);
                let label = per_line as f32 * advance;
                assert!(
                    tile.widest <= label + 0.01,
                    "{:?} draws {} in {label}",
                    tile.caption,
                    tile.widest
                );
            });
        }
    }
}

#[test]
fn issue_805_mixed_khmer_and_hebrew_stays_inside_its_label() {
    let cases = [
        "គណិតវិទ្យា שלום עולם תיקייה מסמך.pdf",
        "ផែនដី مرحبا بالعالم ملفات.pdf",
    ];
    for name in cases {
        for per_line in [10, 13, 16] {
            with_tile(name, per_line, |tile, advance| {
                assert!(tile.tall && tile.lines.len() <= 2);
                let label = per_line as f32 * advance;
                assert!(
                    tile.widest <= label + 0.5,
                    "{:?} draws {} in {label}",
                    tile.caption,
                    tile.widest
                );
            });
        }
    }
}

#[test]
fn issue_805_stacked_khmer_lines_stand_apart_and_latin_ones_keep_the_board() {
    let room = 46.;
    with_tile(KHMER[1], 13, |tile, _| {
        assert_eq!(tile.lines.len(), 2);
        let pitch = tile.pitch(BOARD, px(SIZE), room);
        assert!((pitch - SIZE * TALL_PITCH).abs() < 0.001);
        // The lowest subscript of one line and the highest mark of the next, as Noto Serif Khmer draws them.
        assert!(pitch > (0.34 + 1.11) * SIZE);
        assert!(tile.text_height(2, pitch) <= room);
        // A tight cell gives what it has, and never less than the board.
        assert_eq!(tile.pitch(BOARD, px(SIZE), 38.), 19.);
        assert_eq!(tile.pitch(BOARD, px(SIZE), 20.), BOARD);
    });
    for name in [
        "my-vacation-1.jpeg",
        "\u{8cc7}\u{6599}\u{8cc7}\u{6599}\u{8cc7}\u{6599}\u{8cc7}\u{6599}.txt",
    ] {
        with_tile(name, 13, |tile, _| {
            assert_eq!(tile.lines.len(), 2);
            assert_eq!(tile.pitch(BOARD, px(SIZE), room), BOARD);
        });
    }
}

struct First;
impl crate::grid::FocusFacts for First {
    fn cursor(&self) -> usize {
        0
    }
    fn selected(&self, _: usize) -> bool {
        false
    }
}

struct Host {
    held: Rc<crate::pane::Held>,
    state: Rc<RefCell<GridState>>,
    density: Density,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut view = GridView::new(Metrics::board(), (908., 600.));
        view.density = self.density;
        gpui::div().size_full().child(GridElement::new(
            Rc::clone(&self.held),
            None,
            view,
            Rc::new(First),
            Rc::new(Plain) as Rc<dyn Decor>,
            Overlay::default(),
            Rc::clone(&self.state),
        ))
    }
}

#[gpui::test]
fn issue_805_drawn_khmer_tiles_grow_inside_their_cell_and_tagged_ones_keep_the_board(
    cx: &mut gpui::TestAppContext,
) {
    let row = |name: &str, tags: Option<&str>| RowFacts {
        name: name.into(),
        tags: tags.map(|tag| vec![tag.to_owned()]),
        ..Default::default()
    };
    for density in [Density::Tight, Density::Compact, Density::Comfortable] {
        let state = Rc::new(RefCell::new(GridState::new(gpui::font("JetBrains Mono"))));
        let held = crate::list::bench::held(vec![
            // Long enough to take two lines whatever face the host falls back to.
            row(&KHMER[2].repeat(2), None),
            row(&KHMER[2].repeat(2), Some("red")),
            row("my-vacation-in-lisbon-1.jpeg", None),
        ]);
        let handle = cx.add_window(|_, _| Host {
            held,
            state: Rc::clone(&state),
            density,
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let state = state.borrow();
        let hairline = state.layout.unwrap().metrics.hairline;
        let [khmer, tagged, latin] = [0, 1, 2].map(|row| state.drawn_row(row).unwrap());
        assert_eq!((khmer.lines, tagged.lines, latin.lines), (2, 2, 2));
        assert!(khmer.pitch > BOARD + 2., "{density:?}: {}", khmer.pitch);
        assert!(khmer.pitch <= SIZE * TALL_PITCH + 0.001);
        // The caption box rounds up to a whole pixel.
        assert!(khmer.caption.bottom() <= khmer.cell.bottom() - hairline + 1.);
        assert_eq!((tagged.pitch, latin.pitch), (BOARD, BOARD));
        assert_eq!(khmer.cell.height, latin.cell.height);
    }
}

#[test]
fn a_descender_on_the_second_caption_line_is_not_cut() {
    for density in [Density::Tight, Density::Compact, Density::Comfortable] {
        let mut cx = crate::list::bench::real_cx();
        let state = Rc::new(RefCell::new(GridState::new(gpui::font("JetBrains Mono"))));
        let held = crate::list::bench::held(vec![RowFacts {
            name: "quarterly-numbers-jpg-gypsy.jpg".into(),
            ..Default::default()
        }]);
        let host = Rc::clone(&state);
        let handle = cx.add_window(|_, _| Host {
            held,
            state: host,
            density,
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let state = state.borrow();
        let tile = state.drawn_row(0).unwrap();
        assert_eq!(tile.lines, 2);
        // The baseline stands two pixels under the font's own top, so the last descent ends below the caption box.
        let last = tile.caption.y + tile.pitch + 2.;
        let foot = (last + ascent_and_descent()).ceil();
        let clip = tile.caption_clip();
        assert!(
            foot > tile.caption.bottom(),
            "{density:?}: the box alone cuts it"
        );
        assert!(foot <= clip.bottom(), "{density:?}: {foot} past {clip:?}");
        assert!(clip.bottom() <= tile.cell.bottom(), "{density:?}");
        assert_eq!(
            (clip.x, clip.y, clip.width),
            (tile.caption.x, tile.caption.y, tile.caption.width)
        );
    }
}

fn ascent_and_descent() -> f32 {
    let mut height = 0.;
    with_tile("g", 13, |tile, _| {
        let line = tile.lines[0].run.line();
        height = f32::from(line.ascent) + f32::from(line.descent).abs();
    });
    height
}

#[path = "tile_tag_tests.rs"]
mod tags;
