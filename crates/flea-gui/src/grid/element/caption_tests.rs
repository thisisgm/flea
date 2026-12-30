//! Fixed-pitch Grid captions retain the top-aligned font baseline and its measured extent.
use super::*;

#[gpui::test]
fn visual_geometry_grid_caption_ink_matches_both_docs_boards(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let handle = cx.add_window(|_, _| gpui::Empty);
    cx.update_window(handle.into(), |_, window, _| {
        let state = GridState::new(gpui::font("JetBrains Mono"));
        let run = label_run("archive-tar-bz2.", &state, px(13.), window);
        let line = 12. * 15. / 11.;
        for top in [0., line] {
            assert_eq!(
                caption_baseline(&run, px(top), window),
                window.pixel_snap(px(top + 2.) + run.line().ascent)
            );
        }
        let row = flea::protocol::RowFacts {
            name: "archive-tar-bz2.tar.bz2".into(),
            ..Default::default()
        };
        let shaping = crate::grid::tile::Shaping {
            listing: 1,
            font: state.font.clone(),
            size: px(13.),
            scale: window.scale_factor(),
        };
        let tile = crate::grid::tile::prepare(&row, 16, 2, &shaping, window);
        assert!((tile.text_height(1, line) - (line + 1.)).abs() < 0.001);
        assert!((tile.text_height(2, line) - (2. * line + 1.)).abs() < 0.001);
        assert_eq!(tile.text_height(0, line), 0.);
    })
    .unwrap();
}

#[gpui::test]
fn grid_hidden_names_use_resting_ink_on_solid_and_glass(cx: &mut gpui::TestAppContext) {
    use crate::{palette::hidden_name_ink, window::glass};
    use flea::protocol::RowFacts;
    use gpui::WindowBackgroundAppearance;

    let mut window = cx.add_empty_window();
    window.update(|window, cx| {
        let colors = "mode='light'\nbackground='#eff1f5'\ndark_background='#e3e4e8'\nforeground='#4c4f69'\nmuted='#acb0be'";
        let theme = Theme {
            glass: glass::Inputs::resolve(colors, "", "", false, true),
            ..Theme::from_text(colors)
        };
        let glass_hidden = theme.glass.chrome_inks.unwrap()[glass::HIDDEN_NAME_SLOT];
        cx.set_global(theme);
        let solid_hidden = hidden_name_ink(theme.muted, theme.background);
        assert_ne!(glass_hidden, solid_hidden);
        let plain = RowFacts {
            name: "plain".into(),
            ..RowFacts::default()
        };
        let dot = RowFacts {
            name: ".dot".into(),
            ..RowFacts::default()
        };
        let rule = RowFacts {
            rule_hidden: true,
            ..plain.clone()
        };
        for (appearance, hidden) in [
            (WindowBackgroundAppearance::Opaque, solid_hidden),
            (WindowBackgroundAppearance::Transparent, glass_hidden),
        ] {
            glass::mount(window, appearance, cx);
            let ink = Ink::for_window(window, cx, None);
            let primary = glass::producers::text_ink(ink.foreground, window, cx);
            assert_ne!(primary, hidden);
            for (cursor, selected, hovered, hover_wash) in [
                (false, false, false, true),
                (true, false, false, true),
                (false, true, false, true),
                (true, true, false, true),
                (false, false, true, true),
                (false, false, true, false),
            ] {
                let ink = Ink { hover_wash, ..ink };
                let drawn = super::Drawn {
                    view: 0,
                    listing: 0,
                    cell: Default::default(),
                    slot: Default::default(),
                    caption: Default::default(),
                    painted: Default::default(),
                    picture: None,
                    decoded: None,
                    kind: None,
                    cursor,
                    selected,
                    hovered,
                    editing: false,
                    drop: None,
                    lines: 1,
                    pitch: 0.,
                    washes: None,
                    tile: None,
                    image: None,
                    plugin_icon: None,
                    emblems: [None, None],
                    clip: None,
                    language: None,
                    bold: false,
                    jump_hit: false,
                    painted_mark: Default::default(),
                };
                if cursor && !selected {
                    for active in [false, true] {
                        assert_eq!(
                            plate(&drawn, &ink, active),
                            Some(crate::controls::cursor_wash(ink.foreground, active))
                        );
                    }
                }
                let lit = if selected { ink.selection.ink } else { primary };
                assert_eq!(ink.name(Some(&plain), &drawn, false, window, cx), lit);
                let expected = if cursor || selected || hovered && hover_wash {
                    lit
                } else {
                    hidden
                };
                for row in [&dot, &rule] {
                    assert_eq!(
                        ink.name(Some(row), &drawn, false, window, cx),
                        expected,
                        "{}",
                        row.name
                    );
                }
            }
        }
    });
}

#[test]
fn jump_hit_plate_draws_only_on_unclaimed_jump_matches() {
    let theme = Theme::default();
    let ink = Ink {
        hover_wash: true,
        ..Ink::inherited(&gpui::TextStyle::default(), theme)
    };
    let base = super::Drawn {
        view: 0,
        listing: 1,
        cell: Default::default(),
        slot: Default::default(),
        caption: Default::default(),
        painted: Default::default(),
        picture: None,
        decoded: None,
        kind: None,
        cursor: false,
        selected: false,
        hovered: false,
        editing: false,
        drop: None,
        lines: 1,
        pitch: 0.,
        washes: None,
        tile: None,
        image: None,
        plugin_icon: None,
        emblems: [None, None],
        clip: None,
        language: None,
        bold: false,
        jump_hit: false,
        painted_mark: Default::default(),
    };
    assert_eq!(plate(&base, &ink, true), None);
    let hit = super::Drawn {
        jump_hit: true,
        ..base.clone()
    };
    assert_eq!(
        plate(&hit, &ink, true),
        Some(ink.accent.opacity(crate::list::JUMP_ROW_WASH))
    );
    let cursor = super::Drawn {
        cursor: true,
        ..hit.clone()
    };
    assert_eq!(
        plate(&cursor, &ink, true),
        Some(crate::controls::cursor_wash(ink.foreground, true))
    );
    let selected = super::Drawn {
        selected: true,
        ..hit.clone()
    };
    assert_eq!(plate(&selected, &ink, true), Some(ink.selection.fill));
    let hovered = super::Drawn {
        hovered: true,
        ..hit.clone()
    };
    assert_eq!(
        plate(&hovered, &ink, true),
        Some(ink.foreground.opacity(super::super::HOVER))
    );
    let drop = super::Drawn {
        drop: Some(crate::grid::element::DropKind::Copy),
        ..hit
    };
    assert_eq!(plate(&drop, &ink, true), None);
}

#[gpui::test]
fn grid_element_sets_jump_hit_only_during_active_jump_matches(cx: &mut gpui::TestAppContext) {
    use crate::grid::{
        element::{GridElement, GridState, Overlay, Plain},
        geometry::Metrics,
        FocusFacts, GridView,
    };
    use crate::pane::Held;
    use flea::protocol::RowFacts;
    use gpui::{div, prelude::*, Context, IntoElement, Render, Window};
    use std::{cell::RefCell, rc::Rc};

    struct AtZero;
    impl FocusFacts for AtZero {
        fn cursor(&self) -> usize {
            0
        }
        fn selected(&self, _: usize) -> bool {
            false
        }
    }
    struct Host {
        held: Rc<Held>,
        state: Rc<RefCell<GridState>>,
        overlay: Overlay,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(GridElement::new(
                Rc::clone(&self.held),
                None,
                GridView::new(Metrics::board(), (640., 480.)),
                Rc::new(AtZero),
                Rc::new(Plain),
                self.overlay.clone(),
                Rc::clone(&self.state),
            ))
        }
    }

    let mut held = Held::default();
    held.listing = 1;
    held.total = 3;
    held.rows = vec![
        RowFacts {
            name: "config.toml".into(),
            ..Default::default()
        },
        RowFacts {
            name: "controller.rs".into(),
            ..Default::default()
        },
        RowFacts {
            name: "deploy.yaml".into(),
            ..Default::default()
        },
    ];
    let state = Rc::new(RefCell::new(GridState::omarchy_default()));
    let handle = cx.add_window(|_, _| Host {
        held: Rc::new(held),
        state: Rc::clone(&state),
        overlay: Overlay::default(),
    });
    let draw = |cx: &mut gpui::TestAppContext, overlay: Overlay| {
        handle
            .update(cx, |host, window, _| {
                host.overlay = overlay;
                window.refresh();
            })
            .unwrap();
        cx.run_until_parked_with_frame();
    };

    // Plain view: no jump active.
    draw(cx, Overlay::default());
    assert!(state.borrow().drawn().iter().all(|d| !d.jump_hit));

    // Filter/search mode (query present, jump_matches None): jump_hit stays false, caption washes stay intact.
    draw(
        cx,
        Overlay {
            query: "con".into(),
            jump_matches: None,
            ..Overlay::default()
        },
    );
    {
        let st = state.borrow();
        assert!(st.drawn().iter().all(|d| !d.jump_hit));
        assert!(st.drawn_row(1).unwrap().washes.is_some());
    }

    // Active jump: only matched rows set jump_hit; non-matches stay false with no washes.
    draw(
        cx,
        Overlay {
            query: "con".into(),
            jump_matches: Some(Rc::from([0usize, 1usize])),
            ..Overlay::default()
        },
    );
    let st = state.borrow();
    let r0 = st.drawn_row(0).unwrap();
    let r1 = st.drawn_row(1).unwrap();
    let r2 = st.drawn_row(2).unwrap();
    assert!(r0.jump_hit && r0.bold);
    assert!(r1.jump_hit && r1.washes.is_some());
    assert!(!r2.jump_hit && r2.washes.is_none());
}
