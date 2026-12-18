use crate::{
    columns::{
        element::TrackElement,
        geometry::Slot,
        paint::{ClipMarks, Focus, TrackPaint},
        TrackRows, TrackState, TrackView,
    },
    g2::file_clipboard::marks::GridMarks,
    grid::{
        element::{Decor, DropKind, GridElement, GridState, Overlay, Plain},
        geometry::Metrics,
        FocusSnapshot, GridView,
    },
    list::{
        bench::{bench_typeface, held, real_cx},
        ListElement, ListState, RowStates, CURSOR_WASH, GREY_CURSOR, MARK_FILL,
    },
    palette::Theme,
    window::{
        glass::{self, Inputs, MARKED_WASH, TEXT_CONTRAST},
        startup::View,
    },
};
use flea::{
    protocol::RowFacts,
    theme::{Material, Theme as Core},
};
use gpui::{
    div, prelude::*, px, size, AppContext, Context, Hsla, Window, WindowBackgroundAppearance,
};
use std::{cell::RefCell, rc::Rc};

#[path = "row_icon_controls.rs"]
mod row_icon_controls;
pub(crate) use row_icon_controls::{record_chevron, record_clipboard_mark};

thread_local! {
    static DROP_CAPTIONS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

pub(crate) fn record_drop_caption(ink: Hsla) {
    DROP_CAPTIONS.with_borrow_mut(|inks| {
        if let Some(inks) = inks {
            inks.push(crate::ipc::rows::colour(ink));
        }
    });
}

const WIDTH: f32 = 420.;
const HEIGHT: f32 = 480.;
const MARKED: usize = 1;
const DROP: usize = 2;
const HOVERED: usize = 3;
const LIFTED: usize = 4;
const PLAIN: usize = 5;
const CUT: usize = 6;
const COPIED: usize = 7;

struct Rows {
    view: View,
    grey: bool,
    cursor: usize,
    drop_cue: bool,
    held: Rc<crate::pane::Held>,
    list: Rc<RefCell<ListState>>,
    track: Rc<RefCell<TrackPaint>>,
    grid: Rc<RefCell<GridState>>,
    clipboard: Option<Rc<GridMarks>>,
}

impl Rows {
    fn new(view: View) -> Self {
        let face = bench_typeface();
        let mut grid = GridState::new(face.font.clone());
        grid.set_catalog(&std::sync::Arc::new(crate::test_catalogs::english()));
        let held = held(
            [
                ("cursor", "folder", true),
                ("marked", "audio-x-generic", false),
                ("folder", "folder", true),
                ("hovered", "image-x-generic", false),
                ("lifted", "folder", true),
                ("plain.sh", "text-x-script", false),
                ("cut.sh", "text-x-script", false),
                ("copied.sh", "text-x-script", false),
            ]
            .map(|(name, icon, dir)| RowFacts {
                name: name.into(),
                icon: icon.into(),
                dir,
                ..Default::default()
            })
            .into(),
        );
        Self {
            view,
            grey: false,
            cursor: 0,
            drop_cue: true,
            held,
            list: Rc::new(RefCell::new(ListState::new(face.clone()))),
            track: Rc::new(RefCell::new(TrackPaint::new(face))),
            grid: Rc::new(RefCell::new(grid)),
            clipboard: None,
        }
    }
}

impl Render for Rows {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut grid_view = GridView::new(Metrics::board(), (WIDTH, HEIGHT));
        grid_view.hovered = Some(HOVERED);
        let content = match self.view {
            View::List => ListElement::with_states(
                self.held.clone(),
                0.,
                RowStates {
                    focused: !self.grey,
                    hovered: Some(HOVERED),
                    hover_wash: true,
                    selected: Some(Rc::new([MARKED])),
                    drop_target: self.drop_cue.then_some(DROP),
                    drop_label: Some("Move here".into()),
                    ..RowStates::cursor_only(self.held.listing, self.cursor)
                },
                self.list.clone(),
            )
            .into_any_element(),
            View::Columns => TrackElement::new(
                Rc::new([TrackView {
                    slot: Slot::Active,
                    x: 0.,
                    width: WIDTH,
                    path: "/files".into(),
                    rows: TrackRows::Listing,
                    dim: false,
                    lifted: Some("lifted".into()),
                    lifted_at: Some(LIFTED),
                    divider: false,
                    state: TrackState::Rows,
                    enabled: true,
                }]),
                0,
                Some(self.held.clone()),
                Rc::new(Focus {
                    cursor: Some(self.cursor),
                    grey: self.grey,
                    hover: Some((Slot::Active, HOVERED)),
                    hover_wash: true,
                    selected: Rc::new([MARKED]),
                    drop: Some((Slot::Active, DROP, "Move here".into())),
                    ..Default::default()
                }),
                0.,
                self.clipboard
                    .as_ref()
                    .map(|clip| Rc::clone(&clip.marks) as Rc<dyn ClipMarks>),
                self.track.clone(),
                Rc::default(),
            )
            .into_any_element(),
            View::Grid => GridElement::new(
                self.held.clone(),
                None,
                grid_view,
                Rc::new(FocusSnapshot {
                    cursor: self.cursor,
                    grey: self.grey,
                    selected: Rc::from([MARKED]),
                    ..Default::default()
                }),
                self.clipboard
                    .clone()
                    .map_or_else(|| Rc::new(Plain) as Rc<dyn Decor>, |clip| clip),
                Overlay {
                    drop: Some((DROP, DropKind::Move)),
                    ..Default::default()
                },
                self.grid.clone(),
            )
            .into_any_element(),
            view => panic!("unsupported test view {view:?}"),
        };
        div().size_full().child(content)
    }
}

#[test]
fn glass_p1_views_paint_marked_rows_and_drop_captions() {
    use WindowBackgroundAppearance::{Opaque, Transparent};

    let mut cx = real_cx();
    let colors =
        "background='#2e3440'\ndark_background='#222730'\nforeground='#d8dee9'\naccent='#576580'";
    let theme = Theme {
        glass: Inputs::resolve(colors, "", "", false, true),
        ..Theme::from_text(colors)
    };
    let colors = Core::resolve(colors, "", "", None, "monospace").colors;
    let washes = [
        colors.accent.alpha(f64::from(CURSOR_WASH)),
        colors.foreground.alpha(f64::from(GREY_CURSOR)),
        colors.foreground.alpha(f64::from(MARKED_WASH)),
    ];
    let lifted = Material::from_colors(&colors, true).lift_over_washes(
        colors.accent,
        theme.glass.wanted_alpha,
        TEXT_CONTRAST,
        &washes,
    );
    let glass_drop = lifted.hex();
    let solid_drop = crate::ipc::rows::colour(theme.accent);
    assert_ne!(glass_drop, solid_drop);
    cx.update(|cx| cx.set_global(theme));

    let mut frames = Vec::new();
    let mut expected = Vec::new();
    for view in [View::List, View::Columns, View::Grid] {
        let handle = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, _| Rows::new(view));
        for appearance in [Opaque, Transparent] {
            let (painted_marks, captions) = cx
                .update_window(handle.into(), |_, window, cx| {
                    glass::mount(window, appearance, cx);
                    DROP_CAPTIONS.replace(Some(Vec::new()));
                    window.refresh();
                    window.draw(cx).clear(cx);
                    let quads = window.painted_quads();
                    let themed = selection(view, theme, window, cx).fill;
                    let greys =
                        [MARK_FILL, MARKED_WASH].map(|alpha| theme.foreground.opacity(alpha));
                    let marks = [vec![themed], greys.to_vec()].map(|fills| {
                        quads
                            .iter()
                            .filter(|quad| {
                                quad.background
                                    .as_solid()
                                    .is_some_and(|fill| fills.contains(&fill))
                            })
                            .count()
                    });
                    (marks, DROP_CAPTIONS.take().expect("capture was set"))
                })
                .expect("row paint window");
            let drop_ink = if appearance == Transparent {
                glass_drop.clone()
            } else {
                solid_drop.clone()
            };
            frames.push((view, appearance, painted_marks, captions));
            expected.push((view, appearance, [1, 0], vec![drop_ink]));
        }
        handle
            .update(&mut cx, |_, window, _| window.remove_window())
            .expect("row paint window");
    }
    assert_eq!(frames, expected);
}

#[test]
fn partial_selection_keeps_its_plate_as_the_cursor_enters_and_leaves() {
    let mut cx = real_cx();
    let colors = "background='#1a1b26'\nforeground='#a9b1d6'\naccent='#7aa2f7'";
    let theme = Theme {
        glass: Inputs::resolve(colors, "", "", false, true),
        ..Theme::from_text(colors)
    };
    cx.update(|cx| cx.set_global(theme));
    for view in [View::List, View::Columns, View::Grid] {
        let handle = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, _| Rows::new(view));
        use WindowBackgroundAppearance::{Opaque, Transparent};
        for (appearance, high_contrast) in [
            (Opaque, false),
            (Transparent, false),
            (Opaque, true),
            (Transparent, true),
        ] {
            cx.update(|cx| {
                cx.set_global(Theme {
                    high_contrast,
                    ..theme
                })
            });
            for (grey, mirrored) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut plate = None;
                for cursor in [0, MARKED, 0] {
                    handle
                        .update(&mut cx, |rows, _, _| {
                            rows.grey = grey;
                            rows.cursor = cursor;
                            rows.drop_cue = false;
                        })
                        .unwrap();
                    cx.update_window(handle.into(), |_, window, cx| {
                        window.set_layout_mirrored(mirrored);
                        glass::mount(window, appearance, cx);
                        window.refresh();
                        window.draw(cx).clear(cx);
                        let quads = window.painted_quads();
                        let fill = selection(view, theme, window, cx).fill;
                        assert_ne!(fill, theme.foreground.opacity(MARK_FILL), "grey plate");
                        let mut marked = quads
                            .iter()
                            .filter(|quad| quad.background.as_solid() == Some(fill));
                        let bounds = marked.next().expect("selection plate").bounds;
                        assert!(marked.next().is_none(), "only one member");
                        assert_eq!(
                            *plate.get_or_insert(bounds),
                            bounds,
                            "{view:?} {appearance:?} grey={grey} cursor={cursor}"
                        );
                        let plane = glass::producers::color(
                            glass::producers::Producer::Listing,
                            theme.background,
                            window,
                            cx,
                        );
                        let edge = if view == View::List {
                            let colors = crate::controls::Colors::for_theme(
                                theme,
                                theme.background,
                                theme.foreground,
                            );
                            if grey {
                                colors.quiet
                            } else {
                                colors.focus
                            }
                        } else {
                            crate::palette::Selection::stroke(plane, fill, theme.accent_frame).1
                        };
                        let scale = window.scale_factor();
                        let leading = |quad: &gpui::Bounds<gpui::ScaledPixels>| {
                            if mirrored {
                                bounds.right().0 - quad.right().0
                            } else {
                                quad.left().0 - bounds.left().0
                            }
                        };
                        let inset = if view == View::Grid { 5. } else { 8. };
                        let markers = quads.iter().filter(|quad| {
                            quad.bounds.size.width.0 == 4. * scale
                                && quad.bounds.size.height.0 == 4. * scale
                                && quad.bounds.intersects(&bounds)
                                && leading(&quad.bounds) == inset * scale
                        });
                        assert_eq!(
                            markers.count(),
                            0,
                            "{view:?} uses only the selection surface"
                        );
                        let outlined = quads.iter().any(|quad| {
                            leading(&quad.bounds) == 0.
                                && quad.bounds.top() == bounds.top()
                                && if view == View::Grid {
                                    quad.border_color == edge && quad.border_widths.top.0 > 0.
                                } else {
                                    quad.bounds.size.width.0 < bounds.size.width.0
                                        && quad.background.as_solid() == Some(edge)
                                }
                        });
                        assert_eq!(
                            outlined,
                            cursor == MARKED && (view == View::List || !grey || high_contrast),
                            "{view:?} grey={grey} high_contrast={high_contrast} cursor={cursor}"
                        );
                    })
                    .unwrap();
                }
            }
        }
        handle
            .update(&mut cx, |_, window, _| window.remove_window())
            .unwrap();
    }
}

fn selection(
    view: View,
    theme: Theme,
    window: &gpui::Window,
    cx: &gpui::App,
) -> crate::palette::Selection {
    let theme = cx.try_global::<Theme>().copied().unwrap_or(theme);
    let palette = crate::list::Palette::inherited(&window.text_style(), theme);
    if view == View::List {
        crate::palette::Selection::for_list(&palette, window, cx)
    } else {
        palette.selection.for_window(theme.background, window, cx)
    }
}
