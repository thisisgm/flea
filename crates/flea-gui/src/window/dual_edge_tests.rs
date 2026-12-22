//! The focused Dual pane paints its edge below the path strip, on its column header.
use crate::{
    backend::Backend,
    list::{Metrics, Palette},
    state::{tests::shell_with, Shell},
    window::{composition::Geometry, pane::PaneHost, startup::View},
};
use gpui::{px, size, AppContext, Background, Quad, TestAppContext, WindowHandle};

fn open(cx: &mut TestAppContext, empty: bool) -> WindowHandle<Shell> {
    let (backend, _requests) = Backend::test_channel();
    let handle = cx.open_window(size(px(1100.), px(700.)), |_, cx| {
        let mut shell = shell_with(backend, cx);
        let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
        right
            .pane
            .receive(flea::protocol::Reply::Listed {
                path: "/right".into(),
                total: 8,
            })
            .unwrap();
        right
            .pane
            .receive(flea::protocol::Reply::Rows {
                start: 0,
                rows: vec![flea::protocol::RowFacts::default(); 8],
                listing: 2,
            })
            .unwrap();
        shell.panes[1] = Some(right);
        if empty {
            for host in shell.panes.iter_mut().flatten() {
                host.pane.held = Default::default();
            }
        }
        shell.view = View::Dual;
        shell
    });
    handle
        .update(cx, |shell, window, cx| {
            window.activate_window();
            window.focus(&shell.focus, cx);
        })
        .unwrap();
    cx.run_until_parked();
    handle
}

fn draw(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
) -> (Vec<Quad>, Geometry, Palette, f32, f32) {
    let quads = cx
        .update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.painted_quads()
        })
        .unwrap();
    handle
        .update(cx, |shell, window, cx| {
            let theme = cx
                .try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default();
            (
                quads,
                shell.geometry(window),
                Palette::inherited(&window.text_style(), theme),
                Metrics::for_typeface(&shell.active_typeface()).header,
                window.scale_factor(),
            )
        })
        .unwrap()
}

fn edges(
    quads: &[Quad],
    geometry: &Geometry,
    colour: Background,
    header: f32,
    scale: f32,
) -> Vec<usize> {
    let near = |a: f32, b: f32| (a - b).abs() < 0.1;
    geometry
        .panes
        .iter()
        .enumerate()
        .filter_map(|(side, pane)| {
            quads
                .iter()
                .any(|quad| {
                    quad.background == colour
                        && near(quad.bounds.origin.x.0 / scale, pane.x)
                        && near(quad.bounds.origin.y.0 / scale, pane.y + header)
                        && near(quad.bounds.size.width.0 / scale, 2.)
                        && near(quad.bounds.size.height.0 / scale, header)
                })
                .then_some(side)
        })
        .collect()
}

#[gpui::test]
fn owner_parity_dual_edge_tracks_focus_and_leaves_single_pane(cx: &mut TestAppContext) {
    let handle = open(cx, true);
    for side in [0, 1, 0] {
        handle
            .update(cx, |shell, _, cx| shell.focus_pane(side, cx))
            .unwrap();
        let (quads, geometry, palette, header, scale) = draw(cx, handle);
        assert_eq!(
            edges(
                &quads,
                &geometry,
                palette.controls.focus.into(),
                header,
                scale
            ),
            [side],
            "only the focused pane has a two-pixel edge on its column header"
        );
        let divider = geometry.panes[0].x + geometry.panes[0].width;
        assert!(
            quads.iter().any(|quad| {
                quad.background == Background::from(palette.muted_frame)
                    && (quad.bounds.origin.x.0 / scale - divider).abs() < 0.1
                    && (quad.bounds.size.width.0 / scale - 1.).abs() < 0.1
                    && (quad.bounds.size.height.0 / scale - geometry.panes[0].height).abs() < 0.1
            }),
            "the centre divider remains independent of pane focus"
        );
    }
    handle
        .update(cx, |shell, window, cx| {
            shell.set_view(View::List, window, cx)
        })
        .unwrap();
    let (quads, geometry, palette, header, scale) = draw(cx, handle);
    assert!(edges(
        &quads,
        &geometry,
        palette.controls.focus.into(),
        header,
        scale
    )
    .is_empty());
}

struct Cover;

impl gpui::Render for Cover {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

#[gpui::test]
fn owner_parity_dual_edge_hides_under_cover_and_for_absent_pane(cx: &mut TestAppContext) {
    let handle = open(cx, true);
    handle
        .update(cx, |shell, _, cx| {
            shell.slots.covers[0] = Some(cx.new(|_| Cover).into());
        })
        .unwrap();
    let (quads, geometry, palette, header, scale) = draw(cx, handle);
    assert!(edges(
        &quads,
        &geometry,
        palette.controls.focus.into(),
        header,
        scale
    )
    .is_empty());
    handle
        .update(cx, |shell, window, cx| {
            shell.slots.covers[0] = None;
            shell.panes[0] = None;
            assert!(shell.dual_edge(&geometry, palette, window, cx).is_none());
        })
        .unwrap();
}

fn overlay_ground() -> gpui::Hsla {
    crate::palette::Theme::from_text("background='#123456'").background
}

struct OverlayGround;

impl gpui::Render for OverlayGround {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::Styled;
        gpui::div().size_full().bg(overlay_ground())
    }
}

#[gpui::test]
fn the_focused_dual_edge_paints_below_an_overlapping_overlay_rail(cx: &mut TestAppContext) {
    let handle = open(cx, true);
    handle
        .update(cx, |shell, _, cx| {
            shell.launch.settings = crate::window::startup::Settings::from_json(
                flea::jsondoc::parse(r#"{"places":{"autoHide":true}}"#).unwrap(),
            );
            shell.slots.rail = Some(cx.new(|_| OverlayGround).into());
        })
        .unwrap();
    for side in [0, 1] {
        handle
            .update(cx, |shell, _, cx| shell.focus_pane(side, cx))
            .unwrap();
        let (quads, geometry, palette, header, scale) = draw(cx, handle);
        assert!(geometry.rail_overlay, "the rail must overlap the panes");
        assert_eq!(
            edges(
                &quads,
                &geometry,
                palette.controls.focus.into(),
                header,
                scale
            ),
            [side],
            "the focused pane keeps its complete edge below the rail"
        );
        let (edge_at, edge) = quads
            .iter()
            .enumerate()
            .find(|(_, quad)| {
                quad.background == Background::from(palette.controls.focus)
                    && (quad.bounds.size.height.0 / scale - header).abs() < 0.1
                    && (quad.bounds.origin.x.0 / scale - geometry.panes[side].x).abs() < 0.1
                    && (quad.bounds.origin.y.0 / scale - geometry.panes[side].y - header).abs()
                        < 0.1
            })
            .expect("the pane header edge is painted");
        let (ground_at, ground) = quads
            .iter()
            .enumerate()
            .find(|(_, quad)| quad.background == Background::from(overlay_ground()))
            .expect("the overlay rail paints its ground");
        assert!(
            edge.bounds.intersects(&ground.bounds),
            "the stacking assertion must cover an overlap"
        );
        assert!(
            edge_at < ground_at,
            "the overlay ground must cover the pane edge"
        );
    }
}

#[gpui::test]
fn dual_keyboard_edges_and_selection_follow_the_actual_focus_owner(cx: &mut TestAppContext) {
    use flea::ui_logic_rail_places::{
        order::{Heading, RailSection},
        rail::RailEntry,
    };

    let handle = open(cx, false);
    handle
        .update(cx, |shell, _, cx| {
            shell.mount_rail(cx);
            shell
                .rail
                .as_ref()
                .unwrap()
                .places
                .update(cx, |places, cx| {
                    places.replace_sections(
                        vec![RailSection {
                            heading: Heading::Key("places.heading.places"),
                            rows: vec![RailEntry {
                                label: "Home".into(),
                                glyph: "house",
                                path: "/files".into(),
                                ..Default::default()
                            }],
                        }],
                        cx,
                    );
                    places.key_action("cursorFirst", cx);
                });
            for pane in shell.panes.iter_mut().flatten() {
                *pane.selected = vec![0];
                pane.input.selection.sync(&pane.selected);
            }
        })
        .unwrap();
    let _ = draw(cx, handle);
    for owner in [Some(0), None, Some(1)] {
        handle
            .update(cx, |shell, window, cx| {
                if let Some(side) = owner {
                    shell.focus_pane(side, cx);
                    window.focus(&shell.focus, cx);
                } else {
                    window.focus(&shell.dual_focus.rail, cx);
                }
            })
            .unwrap();
        let (quads, geometry, palette, header, scale) = draw(cx, handle);
        assert_eq!(
            edges(
                &quads,
                &geometry,
                palette.controls.focus.into(),
                header,
                scale
            ),
            Vec::<usize>::new(),
        );
        let near = |a: f32, b: f32| (a - b).abs() < 0.1;
        let ink_at = |x, minimum_y, ink| {
            quads.iter().any(|quad| {
                near(quad.bounds.origin.x.0 / scale, x)
                    && quad.bounds.origin.y.0 / scale >= minimum_y - 0.1
                    && near(quad.bounds.size.width.0 / scale, 2.)
                    && quad.background == Background::from(ink)
            })
        };
        let rail_focus = handle
            .update(cx, |_, window, cx| {
                let theme = cx
                    .try_global::<crate::palette::Theme>()
                    .copied()
                    .unwrap_or_default();
                crate::g2::rail_places::rows::rail_palette(&window.text_style(), theme)
                    .controls
                    .focus
            })
            .unwrap();
        assert_eq!(
            ink_at(geometry.rail.x, geometry.rail.y, rail_focus),
            owner.is_none()
        );

        for (side, pane) in geometry.panes.iter().enumerate() {
            let active = owner == Some(side);
            assert_eq!(
                ink_at(pane.x, pane.y + 2. * header, palette.controls.focus),
                active
            );
            assert_eq!(
                ink_at(pane.x + 3., pane.y + 2. * header, palette.controls.quiet),
                !active
            );
            assert_eq!(
                quads.iter().any(|quad| {
                    near(quad.bounds.origin.x.0 / scale, pane.x)
                        && near(quad.bounds.size.width.0 / scale, pane.width)
                        && quad.background == Background::from(palette.controls.quiet_row)
                }),
                !active,
                "inactive selection uses the neutral plate"
            );
        }
    }
}
