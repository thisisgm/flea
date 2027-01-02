//! Regression tests for offscreen Places reveal-before-mutate across checks, custom tag resets, and choices.
use super::places_group_interaction_tests::{add_font, open_settings, redraw};
use super::tests::english;
use super::view::SettingsView;
use crate::list::bench;
use crate::window::window_controls::tests::drive::catalog;
use flea::jsondoc::{self, Json};
use flea::ui_logic_settings_pages::rows::Kind;
use gpui::{px, Entity, VisualTestContext};

fn row_outside_clip(view: &Entity<SettingsView>, cx: &VisualTestContext, id: &str) -> bool {
    view.read_with(cx, |v, _| {
        let clip = v.probe.bounds("pane-clip").expect("pane-clip");
        let row = v.probe.bounds(&format!("row:{id}")).expect("row bounds");
        row.bottom() <= clip.top() + px(0.5) || row.top() >= clip.bottom() - px(0.5)
    })
}

fn row_below_clip(view: &Entity<SettingsView>, cx: &VisualTestContext, id: &str) -> bool {
    view.read_with(cx, |v, _| {
        let clip = v.probe.bounds("pane-clip").expect("pane-clip");
        let row = v.probe.bounds(&format!("row:{id}")).expect("row bounds");
        row.top() >= clip.bottom() - px(0.5)
    })
}

fn stored_red_tag(view: &Entity<SettingsView>, cx: &VisualTestContext) -> Option<String> {
    view.read_with(cx, |v, _| {
        v.panel
            .document()
            .get("tagNames")
            .and_then(|tags| tags.get("red"))
            .and_then(Json::as_str)
            .map(str::to_owned)
    })
}

fn row_inside_clip(view: &Entity<SettingsView>, cx: &VisualTestContext, id: &str) -> bool {
    view.read_with(cx, |v, _| {
        let clip = v.probe.bounds("pane-clip").expect("pane-clip");
        let row = v.probe.bounds(&format!("row:{id}")).expect("row bounds");
        row.top() >= clip.top() - px(0.5) && row.bottom() <= clip.bottom() + px(0.5)
    })
}

fn arrow_to_row(view: &Entity<SettingsView>, cx: &mut VisualTestContext, id: &str) {
    let steps = view.read_with(cx, |v, _| v.panel.rows.len());
    for _ in 0..steps {
        if view.read_with(cx, |v, _| v.panel.rows[v.panel.cursor].id == id) {
            return;
        }
        cx.simulate_keystrokes("down");
    }
    panic!("row {id} not reachable by arrow keys");
}

fn render_doc(view: &Entity<SettingsView>, cx: &VisualTestContext) -> String {
    view.read_with(cx, |v, _| jsondoc::render(v.panel.document()))
}

#[test]
fn offscreen_places_trash_check_reveals_first_before_mutating() {
    let mut app = bench::real_cx();
    add_font(&mut app);
    let pseudo = catalog("pseudo");

    for key in ["space", "enter"] {
        let (view, mut cx, _) =
            open_settings(&mut app, Json::Null, pseudo.clone(), (560., 720.), 20);
        redraw(&mut cx);
        cx.simulate_keystrokes("end");
        redraw(&mut cx);
        assert_eq!(
            view.read_with(&cx, |v, _| v.panel.rows[v.panel.cursor].id.clone()),
            "trashAutoEmpty"
        );
        let before = render_doc(&view, &cx);

        view.update(&mut cx, |v, cx| {
            v.panel.wheel(-2000.);
            cx.notify();
        });
        redraw(&mut cx);
        assert!(
            row_outside_clip(&view, &cx, "trashAutoEmpty"),
            "{key}: trashAutoEmpty must be outside pane-clip before first key"
        );

        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        assert!(
            row_inside_clip(&view, &cx, "trashAutoEmpty"),
            "{key}: first press must reveal trashAutoEmpty inside pane-clip"
        );
        assert_eq!(
            render_doc(&view, &cx),
            before,
            "{key}: first press on offscreen trashAutoEmpty must not write store"
        );
        assert!(view.read_with(&cx, |v, _| {
            v.panel.document().get("trashAutoEmpty").is_none()
        }));

        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        assert_eq!(
            view.read_with(&cx, |v, _| {
                v.panel
                    .document()
                    .get("trashAutoEmpty")
                    .and_then(Json::as_bool)
            }),
            Some(true),
            "{key}: second press on visible trashAutoEmpty must flip store to true"
        );
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn offscreen_places_custom_tag_reset_reveals_first_before_clearing() {
    let mut app = bench::real_cx();
    add_font(&mut app);
    let pseudo = catalog("pseudo");

    for key in ["delete", "x"] {
        let doc = jsondoc::parse(r#"{"tagNames":{"red":"Urgent"}}"#).unwrap();
        let (view, mut cx, _) = open_settings(&mut app, doc, pseudo.clone(), (560., 720.), 20);
        redraw(&mut cx);
        arrow_to_row(&view, &mut cx, "tagNames.red");
        redraw(&mut cx);
        assert!(!view.read_with(&cx, |v, _| v.panel.editing_tag()));
        let before = render_doc(&view, &cx);

        view.update(&mut cx, |v, cx| {
            v.panel.wheel(-2000.);
            cx.notify();
        });
        redraw(&mut cx);
        assert!(
            row_outside_clip(&view, &cx, "tagNames.red"),
            "{key}: tagNames.red must be outside pane-clip before first key"
        );

        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        assert!(
            row_inside_clip(&view, &cx, "tagNames.red"),
            "{key}: first press must reveal tagNames.red inside pane-clip"
        );
        assert_eq!(
            render_doc(&view, &cx),
            before,
            "{key}: first press on offscreen custom tag must not clear store"
        );

        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        assert_eq!(
            stored_red_tag(&view, &cx),
            Some(String::new()),
            "{key}: second press on visible custom tag must clear stored name"
        );
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn offscreen_places_choice_step_reveals_first_before_stepping() {
    let mut app = bench::real_cx();
    add_font(&mut app);
    let pseudo = catalog("pseudo");

    for key in ["right", "l"] {
        let (view, mut cx, _) =
            open_settings(&mut app, Json::Null, pseudo.clone(), (560., 720.), 20);
        redraw(&mut cx);
        arrow_to_row(&view, &mut cx, "places.sidebarWidth");
        redraw(&mut cx);
        let before = render_doc(&view, &cx);

        view.update(&mut cx, |v, cx| {
            v.panel.wheel(-2000.);
            cx.notify();
        });
        redraw(&mut cx);
        assert!(
            row_outside_clip(&view, &cx, "places.sidebarWidth"),
            "{key}: places.sidebarWidth must be outside pane-clip before first key"
        );

        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        assert!(
            row_inside_clip(&view, &cx, "places.sidebarWidth"),
            "{key}: first press must reveal places.sidebarWidth inside pane-clip"
        );
        assert_eq!(
            render_doc(&view, &cx),
            before,
            "{key}: first press on offscreen Places choice must not step store"
        );

        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        assert_eq!(
            view.read_with(&cx, |v, _| {
                v.panel
                    .document()
                    .get("places")
                    .and_then(|places| places.get("sidebarWidth"))
                    .and_then(Json::as_f64)
            }),
            Some(224.),
            "{key}: second press on visible Places choice must step sidebarWidth"
        );
        cx.update(|window, _| window.remove_window());
    }

    // Offscreen overflowing Places choice: Enter reveals first without opening menu or stepping.
    let (view, mut cx, _) = open_settings(&mut app, Json::Null, pseudo, (560., 720.), 20);
    redraw(&mut cx);
    arrow_to_row(&view, &mut cx, "places.sidebarWidth");
    redraw(&mut cx);
    let before = render_doc(&view, &cx);
    view.update(&mut cx, |v, cx| {
        v.panel.wheel(-2000.);
        cx.notify();
    });
    redraw(&mut cx);
    assert!(row_outside_clip(&view, &cx, "places.sidebarWidth"));
    cx.simulate_keystrokes("enter");
    redraw(&mut cx);
    assert!(row_inside_clip(&view, &cx, "places.sidebarWidth"));
    assert!(!view.read_with(&cx, |v, _| v.choice_menu.opened()));
    assert_eq!(render_doc(&view, &cx), before);
    cx.update(|window, _| window.remove_window());
}

fn open_offscreen_cleared_red_tag_edit(
    app: &mut gpui::TestAppContext,
    pseudo: &std::sync::Arc<flea::i18n::I18n>,
) -> (Entity<SettingsView>, VisualTestContext, String) {
    let doc = jsondoc::parse(r#"{"tagNames":{"red":"Urgent"}}"#).expect("seed tagNames.red");
    let (view, mut cx, _) = open_settings(app, doc, pseudo.clone(), (560., 720.), 20);
    redraw(&mut cx);
    arrow_to_row(&view, &mut cx, "tagNames.red");
    redraw(&mut cx);
    assert!(row_inside_clip(&view, &cx, "tagNames.red"));

    cx.simulate_keystrokes("f2");
    redraw(&mut cx);
    assert!(view.read_with(&cx, |v, _| {
        v.panel.editing_tag() && v.panel.tag_draft() == Some("Urgent")
    }));

    cx.simulate_keystrokes("ctrl-a backspace");
    redraw(&mut cx);
    assert!(view.read_with(&cx, |v, _| {
        v.panel.editing_tag() && v.panel.tag_draft() == Some("")
    }));
    let before = render_doc(&view, &cx);
    assert_eq!(stored_red_tag(&view, &cx), Some("Urgent".to_owned()));

    view.update(&mut cx, |v, cx| {
        v.panel.wheel(-2000.);
        cx.notify();
    });
    redraw(&mut cx);
    assert!(
        row_below_clip(&view, &cx, "tagNames.red"),
        "tagNames.red must be entirely below pane-clip after wheeling to top"
    );
    (view, cx, before)
}

#[test]
fn offscreen_open_tag_edit_reveals_before_commit_and_keeps_escape() {
    let mut app = bench::real_cx();
    add_font(&mut app);
    let pseudo = catalog("pseudo");

    // Down on an offscreen open tag editor reveals first with draft, cursor, and store intact.
    {
        let (view, mut cx, before) = open_offscreen_cleared_red_tag_edit(&mut app, &pseudo);
        cx.simulate_keystrokes("down");
        redraw(&mut cx);
        assert!(row_inside_clip(&view, &cx, "tagNames.red"));
        assert!(view.read_with(&cx, |v, _| {
            v.panel.editing_tag()
                && v.panel.tag_draft() == Some("")
                && v.panel.rows[v.panel.cursor].id == "tagNames.red"
        }));
        assert_eq!(render_doc(&view, &cx), before);
        assert_eq!(stored_red_tag(&view, &cx), Some("Urgent".to_owned()));

        cx.simulate_keystrokes("down");
        redraw(&mut cx);
        assert!(view.read_with(&cx, |v, _| {
            !v.panel.editing_tag() && v.panel.rows[v.panel.cursor].id == "tagNames.orange"
        }));
        assert_eq!(stored_red_tag(&view, &cx), Some(String::new()));
        cx.update(|window, _| window.remove_window());
    }

    // Enter on an offscreen open tag editor reveals first with draft and store intact, then commits.
    {
        let (view, mut cx, before) = open_offscreen_cleared_red_tag_edit(&mut app, &pseudo);
        cx.simulate_keystrokes("enter");
        redraw(&mut cx);
        assert!(row_inside_clip(&view, &cx, "tagNames.red"));
        assert!(view.read_with(&cx, |v, _| {
            v.panel.editing_tag()
                && v.panel.tag_draft() == Some("")
                && v.panel.rows[v.panel.cursor].id == "tagNames.red"
        }));
        assert_eq!(render_doc(&view, &cx), before);
        assert_eq!(stored_red_tag(&view, &cx), Some("Urgent".to_owned()));

        cx.simulate_keystrokes("enter");
        redraw(&mut cx);
        assert!(view.read_with(&cx, |v, _| {
            !v.panel.editing_tag() && v.panel.rows[v.panel.cursor].id == "tagNames.red"
        }));
        assert_eq!(stored_red_tag(&view, &cx), Some(String::new()));
        cx.update(|window, _| window.remove_window());
    }

    // Escape immediately cancels an offscreen open tag editor and keeps the stored name intact.
    {
        let (view, mut cx, before) = open_offscreen_cleared_red_tag_edit(&mut app, &pseudo);
        cx.simulate_keystrokes("escape");
        redraw(&mut cx);
        assert!(view.read_with(&cx, |v, _| {
            !v.panel.editing_tag() && v.panel.tag_draft().is_none()
        }));
        assert_eq!(render_doc(&view, &cx), before);
        assert_eq!(stored_red_tag(&view, &cx), Some("Urgent".to_owned()));
        cx.update(|window, _| window.remove_window());
    }
}

#[test]
fn short_pane_check_before_group_reveals_in_one_press_and_toggles_on_second() {
    let mut app = bench::real_cx();
    add_font(&mut app);
    for key in ["space", "enter"] {
        let (view, mut cx, _) = open_settings(&mut app, Json::Null, english(), (320., 160.), 20);
        redraw(&mut cx);
        arrow_to_row(&view, &mut cx, "places.showTrash");
        redraw(&mut cx);
        view.read_with(&cx, |v, _| {
            let idx = v.panel.cursor;
            let h = v.panel.heights()[idx];
            let s = v.panel.scale;
            let next_ink = s.of(7.) + 1. + s.of(19.) + (s.of(12.) * 0.5).round();
            assert_eq!(v.panel.rows[idx + 1].kind, Kind::Group);
            assert!(h <= v.panel.pane.1 && h + next_ink > v.panel.pane.1);
        });
        let before = render_doc(&view, &cx);
        view.update(&mut cx, |v, cx| {
            v.panel.wheel(-2000.);
            cx.notify();
        });
        redraw(&mut cx);
        assert!(row_below_clip(&view, &cx, "places.showTrash"));
        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        assert_eq!(
            render_doc(&view, &cx),
            before,
            "{key}: press 1 must not toggle"
        );
        assert!(row_inside_clip(&view, &cx, "places.showTrash"));
        cx.simulate_keystrokes(key);
        redraw(&mut cx);
        let stored = view.read_with(&cx, |v, _| {
            v.panel
                .document()
                .get("places")?
                .get("showTrash")?
                .as_bool()
        });
        assert_eq!(
            stored,
            Some(false),
            "{key}: press 2 must toggle immediately"
        );
        cx.update(|window, _| window.remove_window());
    }
}
