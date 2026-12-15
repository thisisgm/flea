//! Glass grounds for split previews, Grid states and the no-match headline.
use super::*;
use gpui::{point, px, Pixels, Point};

/// Grounds in the theme background under one point, as (opaque, translucent); the clear body never counts.
fn layers(window: &Window, background: gpui::Hsla, at: Point<Pixels>) -> (usize, usize) {
    let scale = window.scale_factor();
    let (x, y) = (f32::from(at.x) * scale, f32::from(at.y) * scale);
    let want = gpui::Rgba::from(background);
    let same = |color: &gpui::Hsla| {
        let got = gpui::Rgba::from(*color);
        (got.r - want.r).abs() < 1. / 255.
            && (got.g - want.g).abs() < 1. / 255.
            && (got.b - want.b).abs() < 1. / 255.
    };
    let mut counts = (0, 0);
    for quad in window.painted_quads().iter() {
        let (left, top) = (quad.bounds.origin.x.as_f32(), quad.bounds.origin.y.as_f32());
        let (width, height) = (
            quad.bounds.size.width.as_f32(),
            quad.bounds.size.height.as_f32(),
        );
        if !(left <= x && x < left + width && top <= y && y < top + height) {
            continue;
        }
        match quad.background.as_solid() {
            Some(color) if same(&color) && color.a == 1. => counts.0 += 1,
            Some(color) if same(&color) && color.a > 0. => counts.1 += 1,
            _ => {}
        }
    }
    counts
}

fn centre(x: f32, y: f32, width: f32, height: f32) -> Point<Pixels> {
    point(px(x + width / 2.), px(y + height / 2.))
}

fn background(cx: &gpui::App) -> gpui::Hsla {
    cx.try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default()
        .background
}

/// Starts a read of /glass and answers it with `names`, or with `error`, or not at all when both are absent.
fn land(
    shell: &mut Shell,
    names: Option<&[&str]>,
    error: bool,
    window: &mut Window,
    cx: &mut gpui::Context<Shell>,
) {
    let host = shell.panes[0].as_mut().unwrap();
    let options = crate::pane::swap::Options {
        supersede: true,
        ..Default::default()
    };
    assert!(host.pane.begin("/glass".into(), options, host.pane.now()));
    let mut replies = Vec::new();
    if let Some(names) = names {
        replies.push(flea::protocol::Reply::Listed {
            path: "/glass".into(),
            total: names.len(),
        });
        replies.push(flea::protocol::Reply::Rows {
            start: 0,
            listing: 50,
            rows: names
                .iter()
                .map(|&name| flea::protocol::RowFacts {
                    name: name.into(),
                    ..Default::default()
                })
                .collect(),
        });
    }
    if error {
        replies.push(flea::protocol::Reply::Error {
            operation: "scan".into(),
            path: "/glass".into(),
            message: "I/O error".into(),
            mode: 0,
        });
    }
    for reply in replies {
        shell.receive(0, crate::backend::Event::Reply(reply), window, cx);
    }
}

fn glassy(
    cx: &mut TestAppContext,
    name: &str,
    settings: &str,
) -> (Fixture, WindowHandle<crate::window::root::Root>) {
    let fixture = install(cx, name, &[(2, "[flea]\nbackground-alpha=0.34")]);
    (fixture, launch_with(cx, settings))
}

fn frames(handle: WindowHandle<crate::window::root::Root>, cx: &mut TestAppContext) {
    draw(handle, cx);
    cx.run_until_parked();
    draw(handle, cx);
    cx.update_window(handle.into(), |_, window, cx| {
        crate::window::glass::samples::capture(window, cx)
    })
    .unwrap();
}

#[gpui::test]
fn glass_list_preview_pane_draws_one_translucent_list_ground(cx: &mut TestAppContext) {
    let (fixture, handle) = glassy(
        cx,
        "glass-list-preview",
        r#"{"view":"list","preview":{"list":true}}"#,
    );
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                land(shell, Some(&["a.txt", "b.txt"]), false, window, cx)
            })
        })
        .unwrap();
    frames(handle, cx);
    handle
        .update(cx, |root, window, cx| {
            assert!(crate::window::glass::producers::requested(window, cx) < 1.);
            let geometry = root.shell.read(cx).geometry(window);
            let rect = geometry.list_preview.expect("the List preview is open");
            let at = centre(rect.x, rect.y, rect.width, rect.height);
            assert_eq!(
                layers(window, background(cx), at),
                (0, 1),
                "the preview pane draws exactly one translucent list ground"
            );
            let list = geometry.panes[0];
            let at = centre(list.x, list.y, list.width, list.height);
            let (opaque, translucent) = layers(window, background(cx), at);
            assert_eq!(opaque, 0, "the List rows keep no opaque ground");
            assert!(
                translucent <= 1,
                "the preview ground never spills onto the rows"
            );
        })
        .unwrap();
    stop(handle, cx);
    fixture.cleanup();
}

#[gpui::test]
fn glass_grid_preview_and_tiles_share_the_listing_ground(cx: &mut TestAppContext) {
    let (fixture, handle) = glassy(
        cx,
        "glass-grid-preview",
        r#"{"view":"grid","preview":{"grid":true}}"#,
    );
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                land(shell, Some(&["a.txt", "b.txt"]), false, window, cx)
            })
        })
        .unwrap();
    frames(handle, cx);
    handle
        .update(cx, |root, window, cx| {
            assert!(crate::window::glass::producers::requested(window, cx) < 1.);
            let shell = root.shell.read(cx);
            assert_eq!(
                shell.panes[0].as_ref().unwrap().drawn_view,
                Some(View::Grid)
            );
            let geometry = shell.geometry(window);
            for rect in [geometry.panes[0], geometry.list_preview.unwrap()] {
                let at = centre(rect.x, rect.y, rect.width, rect.height);
                assert_eq!(layers(window, background(cx), at), (0, 1));
            }
        })
        .unwrap();
    stop(handle, cx);
    fixture.cleanup();
}

fn grid_state(cx: &mut TestAppContext, name: &str, kind: crate::pane::Kind) {
    let (fixture, handle) = glassy(cx, name, r#"{"view":"list"}"#);
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                match kind {
                    crate::pane::Kind::Empty => land(shell, Some(&[]), false, window, cx),
                    crate::pane::Kind::Error => land(shell, None, true, window, cx),
                    _ => land(shell, None, false, window, cx),
                }
                shell.set_view(View::Grid, window, cx);
            })
        })
        .unwrap();
    frames(handle, cx);
    handle
        .update(cx, |root, window, cx| {
            let geometry = root.shell.read(cx).geometry(window);
            root.shell.update(cx, |shell, _| {
                let host = shell.panes[0].as_ref().expect("the grid pane");
                assert_eq!(host.drawn_view, Some(View::Grid));
                assert_eq!(host.pane.state.kind, kind);
            });
            assert!(crate::window::glass::producers::requested(window, cx) < 1.);
            let pane = geometry.panes[0];
            let at = centre(pane.x, pane.y, pane.width, pane.height);
            assert_eq!(
                layers(window, background(cx), at),
                (0, 1),
                "a {kind:?} Grid pane draws one translucent list ground"
            );
        })
        .unwrap();
    stop(handle, cx);
    fixture.cleanup();
}

#[gpui::test]
fn glass_empty_grid_pane_draws_the_list_ground(cx: &mut TestAppContext) {
    grid_state(cx, "glass-grid-empty", crate::pane::Kind::Empty);
}

#[gpui::test]
fn glass_error_grid_pane_draws_the_list_ground(cx: &mut TestAppContext) {
    grid_state(cx, "glass-grid-error", crate::pane::Kind::Error);
}

#[gpui::test]
fn glass_loading_grid_pane_draws_the_list_ground(cx: &mut TestAppContext) {
    grid_state(cx, "glass-grid-loading", crate::pane::Kind::Loading);
}

/// Types a filter that matches none of the landed rows.
fn match_nothing(shell: &mut Shell, cx: &mut gpui::Context<Shell>) {
    shell.filter_update(
        0,
        |filter, pane| {
            filter.close(pane);
            filter.start();
            None
        },
        cx,
    );
    shell.filter_update(0, |filter, pane| filter.typed("zzz", pane), cx);
    let host = shell.panes[0].as_ref().unwrap();
    let id = host.filter.owner.asked().expect("the key asked").id;
    let listing = host.pane.held.listing;
    let line = format!(
        r#"{{"t":"filtered","id":{id},"query":"zzz","n":3,"rows":[],"ms":0.010,"listing":{listing}}}"#
    );
    assert!(shell.filter_line(0, &line, cx));
}

#[gpui::test]
fn glass_no_match_headline_draws_one_list_ground_in_every_view(cx: &mut TestAppContext) {
    let (fixture, handle) = glassy(cx, "glass-no-match", r#"{"view":"list"}"#);
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                land(shell, Some(&["a.txt", "b.txt", "c.txt"]), false, window, cx);
                match_nothing(shell, cx);
            })
        })
        .unwrap();
    for (view, selector) in [
        (View::List, "no-match-hero"),
        (View::Grid, "no-match-hero"),
        (View::Columns, "columns-no-match"),
    ] {
        handle
            .update(cx, |root, window, cx| {
                root.shell
                    .update(cx, |shell, cx| shell.set_view(view, window, cx))
            })
            .unwrap();
        frames(handle, cx);
        let hero = VisualTestContext::from_window(handle.into(), cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{view:?} draws the no-match headline"));
        handle
            .update(cx, |_, window, cx| {
                assert!(crate::window::glass::producers::requested(window, cx) < 1.);
                assert_eq!(
                    layers(window, background(cx), hero.center()),
                    (0, 1),
                    "{view:?}: one translucent list ground under the headline, never two"
                );
            })
            .unwrap();
    }
    stop(handle, cx);
    fixture.cleanup();
}
