//! A standing filter in Columns: the active track draws only its matches (EY-10), and no match keeps the columns (EY-12).
use super::{filter, footer};
use crate::{
    backend::Backend,
    columns::{
        geometry::{Line, Slot, DIVIDER},
        TrackRows, TrackState,
    },
    state::Shell,
    visual::geometry::Probe,
    window::{columns_tests::host, startup::View},
};
use flea::jsondoc::Json;
use gpui::{Context, VisualTestContext, Window};

fn active_rows(shell: &Shell) -> Vec<usize> {
    let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
    columns
        .painters
        .get(Slot::Active)
        .expect("the active track painted")
        .borrow()
        .visible()
        .collect()
}

#[test]
fn ey10_columns_draw_only_the_filtered_rows() {
    let mut cx = host::context();
    let (window, _requests) = host::open(&mut cx, "/srv/a/b/c");
    host::change(&mut cx, window, |shell, window, cx| {
        host::settle(shell, window, cx)
    });
    host::frame(&mut cx, window);
    assert_eq!(
        window
            .update(&mut cx, |shell, _, _| active_rows(shell))
            .unwrap(),
        vec![0, 1]
    );
    host::change(&mut cx, window, |shell, _, cx| {
        filter(shell, "d02", 2, 3, "1", cx)
    });
    host::frame(&mut cx, window);
    window
        .update(&mut cx, |shell, _, cx| {
            assert_eq!(
                active_rows(shell),
                vec![1],
                "HIG cols-filter: the column keeps only its match"
            );
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, 1, "the cursor takes the row standing");
            let columns = host.columns.as_ref().unwrap();
            let paint = columns.painters.get(Slot::Active).unwrap().borrow();
            let drawn = paint.drawn.as_ref().unwrap();
            assert_eq!(
                (drawn.row_at(0), drawn.position_of(1), drawn.position_of(0)),
                (Some(1), Some(0), None)
            );
            assert_eq!(footer(shell, cx).0, "1 of 2 shown");
        })
        .unwrap();
}

#[test]
fn ey10_ey12_columns_keep_their_columns_under_the_no_match_headline() {
    let mut cx = host::context();
    let (window, _requests) = host::open_at(&mut cx, "/srv/a/b/c", 2100., 4);
    host::change(&mut cx, window, |shell, window, cx| {
        host::settle(shell, window, cx)
    });
    host::frame(&mut cx, window);
    host::change(&mut cx, window, |shell, _, cx| {
        filter(shell, "zzz", 2, 3, "", cx)
    });
    host::frame(&mut cx, window);
    let (pane, active, parents) = window
        .update(&mut cx, |shell, window, _| {
            assert_eq!(shell.view, View::Columns);
            assert!(
                active_rows(shell).is_empty(),
                "the active column draws no row"
            );
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let parents = columns
                .area
                .tracks()
                .iter()
                .filter(|track| track.slot.index() < Slot::Active.index())
                .count();
            (
                shell.geometry(window).panes[0],
                columns.area.layout.track(Slot::Active).unwrap(),
                parents,
            )
        })
        .unwrap();
    assert!(parents > 0, "the columns before the active one stay");
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    let slot = visual
        .debug_bounds("columns-no-match")
        .expect("HIG cols4-hero-slash: the headline stands in the columns");
    assert!(visual.debug_bounds("no-match-hero").is_some());
    assert_eq!(
        f32::from(slot.origin.x),
        pane.x + active.x,
        "four columns put the headline in the active track"
    );
    assert_eq!(f32::from(slot.size.width), active.width - DIVIDER);
    visual.simulate_mouse_move(
        gpui::point(slot.right(), slot.center().y),
        None,
        gpui::Modifiers::none(),
    );
    host::change(&mut visual, window, |shell, _, _| {
        let area = &shell.panes[0]
            .as_ref()
            .unwrap()
            .columns
            .as_ref()
            .unwrap()
            .area;
        assert!(area.host.edge.hovered);
        assert_eq!(area.host.edge.at, Line::Preview);
    });
}

/// The ids of every role the capture probe reads from the frame drawn last.
fn probed(shell: &Shell, window: &Window) -> Vec<String> {
    let probe = Probe::default();
    shell.visual_view_geometry(&probe, window);
    let data = probe.json(&Json::Null);
    data.get("roles")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .filter_map(|role| role.get("id").and_then(Json::as_str).map(str::to_owned))
        .collect()
}

#[test]
fn ey12_capture_reads_a_blank_child_under_the_no_match_headline() {
    let mut cx = host::context();
    let (window, _requests) = host::open_at(&mut cx, "/srv/a/b/c", 2100., 4);
    host::change(&mut cx, window, |shell, window, cx| {
        host::settle(shell, window, cx)
    });
    host::frame(&mut cx, window);
    let child = format!("columns-0-{}", Slot::Child.index());
    let before = window
        .update(&mut cx, |shell, window, _| probed(shell, window))
        .unwrap();
    assert!(
        before.iter().any(|id| id.starts_with(&child)),
        "the child track painted before the filter: {before:?}"
    );
    host::change(&mut cx, window, |shell, _, cx| {
        filter(shell, "zzz", 2, 3, "", cx)
    });
    host::frame(&mut cx, window);
    window
        .update(&mut cx, |shell, window, _| {
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let child_paint = columns.painters.get(Slot::Child).unwrap().borrow();
            let drawn = child_paint.drawn.as_ref().unwrap();
            assert!(matches!(drawn.view().rows, TrackRows::Blank));
            assert_eq!(drawn.view().state, TrackState::Rows);
            let after = probed(shell, window);
            assert!(after.iter().any(|id| id == &child));
            assert!(after
                .iter()
                .all(|id| !id.starts_with(&format!("{child}-row-"))));
            let active = format!("columns-0-{}", Slot::Active.index());
            assert!(after.iter().any(|id| id.starts_with(&active)));
        })
        .unwrap();
}

fn line(shell: &mut Shell, text: &str, window: &mut Window, cx: &mut Context<Shell>) {
    shell.receive(0, Backend::test_reply_line(text), window, cx);
}

#[test]
fn ey12_columns_search_that_finds_nothing_keeps_the_columns() {
    let mut cx = host::context();
    let (window, _requests) = host::open_at(&mut cx, "/srv/a/b/c", 2100., 4);
    host::change(&mut cx, window, |shell, window, cx| {
        host::settle(shell, window, cx)
    });
    host::frame(&mut cx, window);
    host::change(&mut cx, window, |shell, window, cx| {
        assert!(shell.search_action("search", window, cx));
        assert_eq!(
            shell.view,
            View::Columns,
            "HIG cols4-hero-search: search stays in Columns"
        );
        for key in ["z", "q", "q"] {
            let keystroke = gpui::Keystroke {
                key: key.into(),
                key_char: Some(key.into()),
                ..Default::default()
            };
            shell.key(
                &gpui::KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
        }
        let generation = shell.panes[0].as_ref().unwrap().search.owner.session.r#gen as usize;
        line(
            shell,
            &format!(r#"{{"t":"listed","path":"/srv/a/b/c","n":0,"gen":{generation}}}"#),
            window,
            cx,
        );
        let rows = flea::protocol::Reply::Rows {
            start: 0,
            listing: 10 + generation,
            rows: Vec::new(),
        };
        shell.receive(
            0,
            crate::backend::Event::Session {
                generation,
                reply: rows,
            },
            window,
            cx,
        );
        line(
            shell,
            &format!(
                r#"{{"t":"searched","n":0,"scanned":11,"ms":1,"cancelled":false,"gen":{generation},"walking":false}}"#
            ),
            window,
            cx,
        );
    });
    host::frame(&mut cx, window);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(crate::pane::swap::HOLD_MS));
    cx.run_until_parked();
    host::frame(&mut cx, window);
    let (pane, active, parents) = window
        .update(&mut cx, |shell, window, _| {
            assert_eq!(
                shell.no_match_headline(0).as_deref(),
                Some("NOTHING MATCHES zqq")
            );
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let parents = columns
                .area
                .tracks()
                .iter()
                .filter(|track| track.slot.index() < Slot::Active.index())
                .count();
            (
                shell.geometry(window).panes[0],
                columns.area.layout.active_x(),
                parents,
            )
        })
        .unwrap();
    assert!(parents > 0, "the work and A columns stay");
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    let slot = visual
        .debug_bounds("columns-no-match")
        .expect("the headline stands in the columns, not across the pane");
    assert_eq!(f32::from(slot.origin.x), pane.x + active);
    let (top, strip) = window
        .update(&mut cx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let columns = host.columns.as_ref().unwrap();
            let paint = columns.painters.get(Slot::Parent).unwrap().borrow();
            let top = f32::from(paint.drawn.as_ref().unwrap().bounds.origin.y);
            (top, shell.columns_search_strip(0))
        })
        .unwrap();
    assert!(
        strip > 0.,
        "the search strip takes the header slot over Columns"
    );
    assert_eq!(
        top,
        pane.y + strip,
        "the columns start under the search strip"
    );
}

#[test]
fn columns_keep_the_same_widths_through_folder_file_no_match_and_empty() {
    use crate::{
        backend::Event,
        list::pane::{Held, Move},
    };
    use flea::protocol::Reply;
    use std::rc::Rc;

    for preview in [false, true] {
        let mut cx = host::context();
        let (window, _requests) = host::open(&mut cx, "/srv/a/b/c");
        host::change(&mut cx, window, |shell, window, cx| {
            shell.launch.settings.data =
                flea::jsondoc::parse(&format!(r#"{{"preview":{{"column":{preview}}}}}"#)).unwrap();
            let pane = shell.panes[0].as_mut().unwrap();
            pane.pane.held = Rc::new(Held {
                listing: 3,
                total: 2,
                start: 0,
                rows: vec![host::row("d01", true), host::row("notes.txt", false)],
            });
            pane.changed(&shell.locale);
            shell.sync_columns(window, cx);
            host::settle(shell, window, cx);
        });
        let frame = |cx: &mut _, check: fn(&TrackRows) -> bool| {
            host::frame(cx, window);
            window
                .update(cx, |shell, _, _| {
                    let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
                    let tracks = columns.area.tracks();
                    let child = tracks.last().unwrap();
                    assert!(check(&child.rows));
                    assert!(
                        tracks
                            .iter()
                            .find(|track| track.slot == Slot::Active)
                            .unwrap()
                            .divider
                    );
                    tracks
                        .iter()
                        .map(|track| {
                            let paint = columns.painters.get(track.slot).unwrap().borrow();
                            let drawn = paint.drawn.as_ref().unwrap();
                            assert_eq!(drawn.view(), track);
                            (drawn.bounds.origin.x, drawn.bounds.size.width)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap()
        };
        let folder = frame(&mut cx, |rows| matches!(rows, TrackRows::Peek(_)));
        host::change(&mut cx, window, |shell, window, cx| {
            assert!(shell.panes[0]
                .as_mut()
                .unwrap()
                .pane
                .move_cursor(Move::Down));
            shell.sync_columns(window, cx);
        });
        let file = if preview {
            frame(&mut cx, |rows| matches!(rows, TrackRows::Preview))
        } else {
            frame(&mut cx, |rows| matches!(rows, TrackRows::Blank))
        };
        host::change(&mut cx, window, |shell, _, cx| {
            let port = &mut shell.panes[0].as_mut().unwrap().preview_port;
            crate::columns::preview_host::ThirdSwap::hold(port, "/srv/a/b/c\n1");
            filter(shell, "zzz", 2, 3, "", cx);
        });
        let no_match = frame(&mut cx, |rows| matches!(rows, TrackRows::Blank));
        host::change(&mut cx, window, |shell, window, cx| {
            assert_eq!(footer(shell, cx).0, "0 of 2 shown");
            shell.filter_update(
                0,
                |filter, pane| {
                    filter.close(pane);
                    None
                },
                cx,
            );
            for reply in [
                Reply::Listed {
                    path: "/srv/a/b/c".into(),
                    total: 0,
                },
                Reply::Rows {
                    start: 0,
                    listing: 4,
                    rows: Vec::new(),
                },
            ] {
                shell.receive(0, Event::Reply(reply), window, cx);
            }
        });
        let empty = frame(&mut cx, |rows| matches!(rows, TrackRows::Blank));
        assert_eq!(folder, file);
        assert_eq!(file, no_match);
        assert_eq!(no_match, empty);
    }
}
