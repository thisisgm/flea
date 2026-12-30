use super::TrackElement;
use crate::{
    columns::{
        geometry::Slot,
        paint::{Focus, Palette, TrackPaint},
        peeks::Peeked,
        tracks::{TrackRows, TrackState, TrackView},
    },
    list::bench::{bench_typeface, held, real_cx},
    palette::{color, hidden_name_ink, Theme},
};
use flea::{jsondoc, protocol::RowFacts, theme::ratio};
use gpui::{div, prelude::*, px, rgb, size, Context, Hsla, TestAppContext, TextStyle, Window};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    static INKS: RefCell<Option<Vec<(usize, Hsla)>>> = const { RefCell::new(None) };
}

pub(super) fn record(index: usize, ink: Hsla) {
    INKS.with_borrow_mut(|inks| {
        if let Some(inks) = inks {
            inks.push((index, ink));
        }
    });
}

struct Track {
    views: Rc<[TrackView]>,
    held: Rc<crate::pane::Held>,
    focus: Rc<Focus>,
    paint: Rc<RefCell<TrackPaint>>,
}

impl Render for Track {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            TrackElement::new(
                self.views.clone(),
                0,
                Some(self.held.clone()),
                self.focus.clone(),
                0.,
                None,
                self.paint.clone(),
                Rc::default(),
            )
            .with_languages(false),
        )
    }
}

#[test]
fn columns_hidden_names_respect_the_tracks_normal_ink() {
    let reply = jsondoc::parse(
        r#"{"t":"peeked","path":"/docs","n":4,"rows":[
            {"n":"plain"},{"n":".dotfile"},{"n":"quiet","h":true},{"n":"shown","h":false}
        ]}"#,
    )
    .unwrap();
    let peek = Peeked::from_json(&reply).unwrap().unwrap();
    let listing = held(
        peek.rows
            .iter()
            .map(|row| RowFacts {
                name: row.name.clone(),
                rule_hidden: row.rule_hidden,
                ..RowFacts::default()
            })
            .collect(),
    );
    let mut cx = real_cx();
    for (slot, dim, rows) in [
        (Slot::Active, false, TrackRows::Listing),
        (Slot::Parent, true, TrackRows::Peek(peek.rows.clone())),
    ] {
        let window = cx.open_window(size(px(320.), px(200.)), |_, _| Track {
            views: vec![TrackView {
                slot,
                x: 0.,
                width: 320.,
                path: "/docs".into(),
                rows,
                dim,
                lifted: None,
                lifted_at: None,
                divider: false,
                state: TrackState::Rows,
                enabled: true,
            }]
            .into(),
            held: listing.clone(),
            focus: Rc::default(),
            paint: Rc::new(RefCell::new(TrackPaint::new(bench_typeface()))),
        });
        for (ground, primary, muted, use_hidden) in [
            (0x202020, 0xeeeeee, 0x555555, false),
            (0x202020, 0xeeeeee, 0xaaaaaa, true),
            (0xf4f4f4, 0x222222, 0xaaaaaa, false),
            (0xf4f4f4, 0x222222, 0x444444, true),
        ] {
            let theme = Theme {
                background: rgb(ground).into(),
                foreground: rgb(primary).into(),
                muted: rgb(muted).into(),
                ..Theme::default()
            };
            cx.update(|cx| cx.set_global(theme));
            let palette = Palette::inherited(&TextStyle::default(), theme);
            let normal = if dim {
                palette.muted
            } else {
                palette.foreground
            };
            let quiet = hidden_name_ink(palette.muted, palette.background);
            let ground = color(palette.background).quantized();
            let contrast = |ink| ratio(color(ink).over(ground).quantized(), ground);
            for (selected, hover) in [(false, None), (true, None)]
                .into_iter()
                .chain((0..4).map(|index| (false, Some(index))))
            {
                window
                    .update(&mut cx, |track, _, cx| {
                        track.focus = Rc::new(Focus {
                            selected: if selected {
                                vec![0, 1, 2, 3].into()
                            } else {
                                Default::default()
                            },
                            hover: hover.map(|index| (slot, index)),
                            hover_wash: true,
                            ..Focus::default()
                        });
                        cx.notify();
                    })
                    .unwrap();
                let inks = cx
                    .update_window(window.into(), |_, window, cx| {
                        window.refresh();
                        INKS.with_borrow_mut(|inks| *inks = Some(Vec::new()));
                        window.draw(cx);
                        INKS.with_borrow_mut(|inks| inks.take().unwrap())
                    })
                    .unwrap();
                assert_eq!(inks.len(), 4);
                for (index, ink) in inks {
                    if selected && !dim {
                        let selected_ground =
                            color(palette.selection.fill).over(ground).quantized();
                        assert!(ratio(color(ink).quantized(), selected_ground) >= 4.5);
                        continue;
                    }
                    let hidden = matches!(index, 1 | 2);
                    let plated = hover == Some(index);
                    let expected = if hidden && !plated && (!dim || use_hidden) {
                        quiet
                    } else {
                        normal
                    };
                    assert_eq!(
                        ink, expected,
                        "{slot:?} row={index} selected={selected} hover={hover:?} muted={muted:x}"
                    );
                    assert!(contrast(ink) <= contrast(normal));
                    if expected != normal {
                        assert!(contrast(ink) < contrast(normal));
                    }
                }
            }
        }
    }
}

#[gpui::test]
fn columns_cursor_on_a_marked_row_keeps_the_custom_selection_ink(cx: &mut TestAppContext) {
    let reply = jsondoc::parse(
        r#"{"t":"peeked","path":"/docs","n":4,"rows":[{"n":"a"},{"n":"b"},{"n":"c"},{"n":"d"}]}"#,
    )
    .unwrap();
    let peek = Peeked::from_json(&reply).unwrap().unwrap();
    let listing = held(
        peek.rows
            .iter()
            .map(|row| RowFacts {
                name: row.name.clone(),
                ..RowFacts::default()
            })
            .collect(),
    );
    let colors = "background='#1a1b26'\nforeground='#a9b1d6'\naccent='#7aa2f7'\nselection_background='#f5e0dc'\nselection_foreground='#1e1e2e'";
    let theme = Theme::from_text(colors);
    cx.update(|cx| cx.set_global(theme));
    let window = cx.open_window(size(px(320.), px(200.)), |_, _| Track {
        views: vec![TrackView {
            slot: Slot::Active,
            x: 0.,
            width: 320.,
            path: "/docs".into(),
            rows: TrackRows::Listing,
            dim: false,
            lifted: None,
            lifted_at: None,
            divider: false,
            state: TrackState::Rows,
            enabled: true,
        }]
        .into(),
        held: listing,
        focus: Rc::new(Focus {
            cursor: Some(1),
            selected: vec![1].into(),
            ..Focus::default()
        }),
        paint: Rc::new(RefCell::new(TrackPaint::new(bench_typeface()))),
    });
    let inks = cx
        .update_window(window.into(), |_, window, cx| {
            window.refresh();
            INKS.with_borrow_mut(|inks| *inks = Some(Vec::new()));
            window.draw(cx);
            INKS.with_borrow_mut(|inks| inks.take().unwrap())
        })
        .unwrap();
    let palette = Palette::inherited(&TextStyle::default(), theme);
    let expected = theme.marked_ink.expect("explicit selection ink");
    assert_ne!(palette.controls.bright, expected);
    let (_, painted) = inks
        .iter()
        .find(|(index, _)| *index == 1)
        .copied()
        .expect("the marked row painted its name");
    assert_eq!(
        color(painted).quantized(),
        color(expected).quantized(),
        "a focused cursor on a marked row keeps its selection ink"
    );
}

#[test]
fn rtl_columns_match_highlight_lands_on_matched_glyphs() {
    struct QueryTrack {
        views: Rc<[TrackView]>,
        held: Rc<crate::pane::Held>,
        focus: Rc<Focus>,
        paint: Rc<RefCell<TrackPaint>>,
    }
    impl Render for QueryTrack {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                TrackElement::new(
                    self.views.clone(),
                    0,
                    Some(self.held.clone()),
                    self.focus.clone(),
                    0.,
                    None,
                    self.paint.clone(),
                    Rc::default(),
                )
                .with_query("re".into())
                .with_languages(false),
            )
        }
    }
    let listing = held(vec![
        RowFacts {
            name: "Projects".into(),
            mode: 0o100644,
            ..RowFacts::default()
        },
        RowFacts {
            name: "Other".into(),
            mode: 0o100644,
            ..RowFacts::default()
        },
    ]);
    let mut cx = real_cx();
    let paint = Rc::new(RefCell::new(TrackPaint::new(bench_typeface())));
    let window = cx.open_window(size(px(320.), px(200.)), |window, _| {
        window.set_scale_factor(1.);
        window.set_layout_mirrored(true);
        QueryTrack {
            views: vec![TrackView {
                slot: Slot::Active,
                x: 0.,
                width: 320.,
                path: "/docs".into(),
                rows: TrackRows::Listing,
                dim: false,
                lifted: None,
                lifted_at: None,
                divider: false,
                state: TrackState::Rows,
                enabled: true,
            }]
            .into(),
            held: listing,
            focus: Rc::new(Focus {
                cursor: Some(1),
                ..Focus::default()
            }),
            paint: paint.clone(),
        }
    });
    let (quads, win_w, name_x, line_width, wash_start, wash_end) = cx
        .update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx);
            let p = paint.borrow();
            let drawn = p.drawn.as_ref().unwrap();
            let (_, prepared, _) = &p.visible[0];
            let prepared = prepared.as_ref().unwrap();
            let (from, to) = prepared.washes(false, false)[0];
            let name_x = super::cells_in(320., &drawn.metrics, true, false, drawn.size_w).name_x;
            (
                window.painted_quads(),
                f32::from(window.viewport_size().width),
                name_x,
                f32::from(prepared.name(false).line().width),
                f32::from(from),
                f32::from(to),
            )
        })
        .unwrap();
    let expected_phys_left = win_w - (name_x + line_width) + wash_start;
    let expected_phys_width = wash_end - wash_start;
    let hit = quads.iter().find(|q| {
        (q.bounds.origin.x.0 - expected_phys_left).abs() <= 1.0
            && (q.bounds.size.width.0 - expected_phys_width).abs() <= 1.0
    });
    assert!(
        hit.is_some(),
        "expected RTL columns wash at x={expected_phys_left:.2} w={expected_phys_width:.2}; quads={:?}",
        quads.iter().map(|q| q.bounds).collect::<Vec<_>>()
    );
}
