//! Regression tests for Settings search heading activation, offscreen Places reveal-before-mutate, and search result resize reveal.
use super::{
    geometry as g,
    panel::Panel,
    seams::{Facts, MemoryStore, Request},
    view::SettingsView,
};
use crate::{list::bench, window::window_controls::tests::drive::catalog};
use flea::jsondoc::Json;
use flea::ui_logic_settings_pages::rows::Kind;
use gpui::{
    accesskit::{Action, ActionRequest, Role as AkRole, TreeId},
    px, size, Entity, Modifiers, MouseButton, Pixels, VisualTestContext,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

pub(super) fn add_font(app: &mut gpui::TestAppContext) {
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
}

pub(super) fn open_settings(
    app: &mut gpui::TestAppContext,
    doc: Json,
    cat: std::sync::Arc<flea::i18n::I18n>,
    dims: (f32, f32),
    text_size: u32,
) -> (
    Entity<SettingsView>,
    VisualTestContext,
    Rc<RefCell<Vec<Request>>>,
) {
    let emitted = Rc::new(RefCell::new(Vec::new()));
    let seen = emitted.clone();
    let rtl = cat.locale().right_to_left;
    let mut panel = Panel::new(Box::new(MemoryStore::new(doc)), Facts::default(), cat);
    panel.show_section("places");
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.activate_window();
        window.set_layout_mirrored(rtl);
        let mut view = SettingsView::new(panel, cx);
        view.typeface = bench::bench_typeface().at_base(text_size);
        window.focus(&view.focus, cx);
        view
    });
    let sub = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, req: &Request, _| {
            seen.borrow_mut().push(req.clone());
        })
    });
    std::mem::forget(sub);
    cx.simulate_resize(size(px(dims.0), px(dims.1)));
    (view, cx, emitted)
}

pub(super) fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn click_at(cx: &mut VisualTestContext, pos: gpui::Point<Pixels>) {
    cx.simulate_mouse_down(pos, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(pos, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

#[test]
fn search_section_only_group_heading_opens_places_without_adding_favorite() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    for mode in ["title-click", "section-click", "a11y-click"] {
        let (view, mut cx, emitted) =
            open_settings(&mut app, Json::Null, catalog("pseudo"), (560., 720.), 20);
        cx.simulate_accessibility_activation();
        let query = view.read_with(&cx, |v, _| {
            v.panel
                .rows
                .iter()
                .find(|row| row.action == "addFavourite")
                .unwrap()
                .label
                .resolve(&v.panel.catalog)
        });
        view.update(&mut cx, |v, cx| {
            v.panel.show_section("view");
            v.panel.open_search();
            v.panel.query_changed(query.clone());
            cx.notify();
        });
        redraw(&mut cx);
        emitted.borrow_mut().clear();

        match mode {
            "title-click" => {
                let pos = view.read_with(&cx, |v, _| {
                    v.probe
                        .bounds("group-title:0")
                        .expect("title bounds")
                        .center()
                });
                click_at(&mut cx, pos);
            }
            "section-click" => {
                let pos = view.read_with(&cx, |v, _| {
                    v.probe
                        .bounds("group-section:0")
                        .expect("section bounds")
                        .center()
                });
                click_at(&mut cx, pos);
            }
            _ => {
                let node_id = cx.update(|window, _| {
                    let update = window.last_a11y_update().expect("a11y update");
                    update
                        .tree
                        .nodes
                        .iter()
                        .find(|(_, n)| {
                            n.role() == AkRole::Button && n.label() == Some(query.as_str())
                        })
                        .map(|(id, _)| *id)
                        .expect("Favorites search heading Button node")
                });
                cx.update(|window, cx| {
                    window.perform_a11y_action(
                        ActionRequest {
                            action: Action::Click,
                            target_tree: TreeId::ROOT,
                            target_node: node_id,
                            data: None,
                        },
                        cx,
                    );
                });
                cx.run_until_parked();
            }
        }

        let (section, cursor_action, searching) = view.read_with(&cx, |v, _| {
            (
                v.panel.section,
                v.panel.rows[v.panel.cursor].action,
                v.panel.searching(),
            )
        });
        assert_eq!(section, "places", "{mode}: must open Places");
        assert_eq!(
            cursor_action, "addFavourite",
            "{mode}: must land on Favorites"
        );
        assert!(!searching, "{mode}: search must close");
        assert!(
            !emitted
                .borrow()
                .contains(&Request::Host("addFavourite".into())),
            "{mode}: search heading must not emit addFavourite"
        );

        redraw(&mut cx);
        let add_pos = cx
            .debug_bounds("settings-group-action")
            .expect("explicit Add button on Places")
            .center();
        click_at(&mut cx, add_pos);
        let adds = emitted
            .borrow()
            .iter()
            .filter(|r| **r == Request::Host("addFavourite".into()))
            .count();
        assert_eq!(adds, 1, "{mode}: explicit Add on Places must emit once");
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn offscreen_places_action_and_favorites_reveal_first_before_mutating() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    // 1. Offscreen Places Group action (Add This Folder): Space and Enter reveal first.
    let (view, mut cx, emitted) =
        open_settings(&mut app, Json::Null, catalog("pseudo"), (560., 720.), 20);
    redraw(&mut cx);
    let fav_group = view.read_with(&cx, |v, _| {
        v.panel
            .rows
            .iter()
            .position(|r| r.action == "addFavourite")
            .unwrap()
    });
    assert_eq!(view.read_with(&cx, |v, _| v.panel.cursor), fav_group);

    for key in ["space", "enter"] {
        view.update(&mut cx, |v, cx| {
            v.panel.wheel(240.);
            cx.notify();
        });
        redraw(&mut cx);
        assert!(view.read_with(&cx, |v, _| v.panel.scroll > 100.));
        emitted.borrow_mut().clear();

        cx.simulate_keystrokes(key);
        assert!(
            emitted.borrow().is_empty(),
            "{key}: first press on offscreen Add must reveal without mutating"
        );
        assert_eq!(
            view.read_with(&cx, |v, _| v.panel.scroll),
            0.,
            "{key}: first press must scroll Add back into view"
        );

        cx.simulate_keystrokes(key);
        assert_eq!(
            emitted.borrow().as_slice(),
            &[Request::Host("addFavourite".into())],
            "{key}: second press on visible Add must mutate once"
        );
    }
    cx.update(|window, _| window.remove_window());

    // 2. Offscreen saved Favourite rows: Delete and Shift+J reveal first without mutating.
    let doc = flea::jsondoc::parse(
        r#"{"places":{"favourites":[{"label":"Docs","path":"/tmp/fav-a"},{"label":"Media","path":"/tmp/fav-b"}]}}"#,
    )
    .unwrap();
    let (view, mut cx, emitted) = open_settings(&mut app, doc, catalog("pseudo"), (560., 460.), 20);
    redraw(&mut cx);
    let first_fav = view.read_with(&cx, |v, _| {
        v.panel
            .rows
            .iter()
            .position(|r| r.kind == Kind::Favourite)
            .expect("first saved favourite")
    });
    view.update(&mut cx, |v, cx| {
        v.panel.focus_pane_row(first_fav);
        v.panel.reveal();
        cx.notify();
    });
    redraw(&mut cx);

    for (key, expected) in [
        ("delete", Request::RemoveFavourite(0)),
        ("shift-j", Request::MoveFavourite { from: 0, to: 1 }),
    ] {
        view.update(&mut cx, |v, cx| {
            v.panel.wheel(400.);
            cx.notify();
        });
        redraw(&mut cx);
        assert!(view.read_with(&cx, |v, _| v.panel.scroll > 150.));
        emitted.borrow_mut().clear();

        cx.simulate_keystrokes(key);
        assert!(
            emitted.borrow().is_empty(),
            "{key}: first press on offscreen favourite must reveal without mutating"
        );
        redraw(&mut cx);
        let visible = view.read_with(&cx, |v, _| {
            let clip = v.probe.bounds("pane-clip").unwrap();
            let row = v
                .probe
                .bounds(&format!("row:{}", v.panel.rows[first_fav].id))
                .unwrap();
            row.top() >= clip.top() - px(0.5) && row.bottom() <= clip.bottom() + px(0.5)
        });
        assert!(visible, "{key}: first press must bring favourite into view");

        cx.simulate_keystrokes(key);
        assert_eq!(
            emitted.borrow().as_slice(),
            &[expected],
            "{key}: second press on visible favourite must mutate once"
        );
    }
    cx.update(|window, _| window.remove_window());
}

#[test]
fn resizing_settings_search_results_keeps_selected_hit_visible_both_directions() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    let (view, mut cx, _) =
        open_settings(&mut app, Json::Null, catalog("pseudo"), (1280., 800.), 20);
    view.update(&mut cx, |v, cx| {
        v.panel.open_search();
        v.panel.query_changed("longer".into());
        cx.notify();
    });
    redraw(&mut cx);

    let total_hits = view.read_with(&cx, |v, _| {
        v.panel
            .results
            .iter()
            .map(|g| g.hits.len().max(1))
            .sum::<usize>()
    });
    assert!(total_hits >= 10);
    for _ in 0..(total_hits - 1) {
        cx.simulate_keystrokes("down");
    }
    redraw(&mut cx);

    let assert_hit_clear = |cx: &mut VisualTestContext, label: &str| {
        view.read_with(cx, |v, _| {
            let (sec, row_idx) = v.panel.hit_target().expect("selected hit target");
            let id = &v.panel.everything_rows(sec)[row_idx].id;
            let clip = v.probe.bounds("pane-clip").expect("pane-clip");
            let row = v
                .probe
                .bounds(&format!("row:{id}"))
                .expect("selected row bounds");
            let fade = if v.panel.results_height - v.panel.results_scroll - v.panel.pane.1 > g::BORDER
            {
                v.panel.scale.of(g::FADE)
            } else {
                0.
            };
            assert!(
                row.top() >= clip.top() - px(0.5)
                    && row.bottom() <= clip.bottom() - px(fade) + px(0.5),
                "{label}: selected hit {id} {row:?} clipped/faded in {clip:?} (fade={fade} scroll={} res_h={} pane={:?})",
                v.panel.results_scroll,
                v.panel.results_height,
                v.panel.pane
            );
        });
    };

    assert_hit_clear(&mut cx, "wide-initial");
    cx.simulate_resize(size(px(560.), px(720.)));
    redraw(&mut cx);
    assert_hit_clear(&mut cx, "narrow-after-shrink");
    cx.simulate_resize(size(px(1280.), px(800.)));
    redraw(&mut cx);
    assert_hit_clear(&mut cx, "wide-after-grow");

    // Deliberate manual wheel scroll on an unchanged frame must be preserved.
    let before = view.read_with(&cx, |v, _| v.panel.results_scroll);
    view.update(&mut cx, |v, cx| {
        v.panel.wheel(-120.);
        cx.notify();
    });
    redraw(&mut cx);
    let after = view.read_with(&cx, |v, _| v.panel.results_scroll);
    assert!(
        after < before - 10.,
        "manual wheel scroll must stick: {before} -> {after}"
    );
    cx.update(|window, _| window.remove_window());
}
