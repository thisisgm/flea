//! What reaches a pane while a page stands over it, a late reply, a resize or a timer, waits for the page to leave.
use super::rig::{Place, Rig, SIZES};
use crate::{
    backend::{Backend, Event},
    columns::{geometry::Slot, peeks::peek_key, TrackRows, TrackState},
    g2::{archive_flash::Cover, network_shares::mount::Effect, quick_look_overlay::jail},
    window::{
        columns_tests::host::peek,
        dispatch::test_shell::{land, land_on, row, sent},
        startup::View,
    },
};
use flea::protocol::{Reply, RowFacts};
use gpui::{point, px, Modifiers, TestAppContext};
use std::time::Duration;

#[path = "cover_late_r4.rs"]
mod r4;

const COVERS: [Place; 3] = [Place::Trash, Place::Flash, Place::Shares];
const LIST: &str = r#", "total":1,"start":0,"present":["trash:///a"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6}]"#;

fn asks(name: &str) -> Vec<String> {
    let name = format!(r#""c":"{name}""#);
    let lines = sent().into_iter();
    lines.filter(|line| line.contains(&name)).collect()
}

fn wait(rig: &mut Rig, ms: u64) {
    rig.cx.executor().advance_clock(Duration::from_millis(ms));
    rig.cx.run_until_parked();
}

fn entries(rows: std::ops::Range<usize>) -> Vec<RowFacts> {
    rows.map(|at| row(&format!("entry-{at:04}"), at == 0))
        .collect()
}

/// A folder of `total` rows that holds its first answer.
fn folder(rig: &mut Rig, total: usize) {
    rig.cx.simulate_keystrokes("f5");
    let first = rig.edit(|shell, _, _| {
        let asked = shell.panes[0].as_ref().unwrap().pane.swap.pending.as_ref();
        asked.expect("the folder is asked for again").first
    });
    let (shell, cx) = (rig.shell.clone(), &mut *rig.cx);
    land_on(
        &shell,
        cx,
        0,
        "/files",
        entries(0..first.min(total)),
        total,
        3,
    );
}

/// Answers the rows window the folder still waits for, until it asks for no more.
fn serve(rig: &mut Rig, total: usize) {
    for _ in 0..8 {
        let owed = rig.edit(|shell, window, cx| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            let Some(ask) = pane.requests.outstanding else {
                return false;
            };
            let rows = Reply::Rows {
                start: ask.start,
                rows: entries(ask.start..(ask.start + ask.count).min(total)),
                listing: 3,
            };
            let rows = Event::test_answer(rows, pane);
            shell.receive(0, rows, window, cx);
            true
        });
        rig.draw();
        if !owed {
            return;
        }
    }
    panic!("the folder keeps asking for rows");
}

fn rebuilt(rig: &mut Rig) -> usize {
    rig.edit(|shell, _, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        columns.area.tracks_rebuilt()
    })
}

/// The rows one of the drawn columns shows, once it shows any.
fn column(rig: &mut Rig, slot: Slot) -> Option<Vec<String>> {
    rig.edit(|shell, _, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        let tracks = columns.area.tracks().iter();
        let track = tracks.clone().find(|track| track.slot == slot)?;
        match &track.rows {
            TrackRows::Peek(rows) if track.state == TrackState::Rows => {
                Some(rows.iter().map(|row| row.name.clone()).collect())
            }
            _ => None,
        }
    })
}

/// Columns asked for its neighbours before the page came: their answers are kept, and drawn once the page leaves.
#[gpui::test]
fn a_late_column_lays_nothing_out_until_the_page_leaves(cx: &mut TestAppContext) {
    for place in COVERS {
        let mut rig = Rig::new(cx, SIZES[2]);
        rig.view(View::Columns);
        sent();
        folder(&mut rig, 40);
        let child = "/files/entry-0000";
        assert!(
            asks("peek").iter().any(|line| line.contains(child)),
            "{place:?}: Columns asked for the cursor's folder"
        );
        rig.enter(place, 0);
        let before = rebuilt(&mut rig);
        rig.edit(|shell, window, cx| {
            peek(
                shell,
                "/",
                &[("files", true), ("home", true)],
                false,
                window,
                cx,
            );
            peek(shell, child, &[("inside", false)], false, window, cx);
        });
        rig.paint();
        assert_eq!(rebuilt(&mut rig), before, "{place:?}: built while hidden");
        assert_eq!(asks("peek"), [""; 0], "{place:?}: asked while hidden");
        rig.edit(|shell, _, _| {
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            for path in ["/", child] {
                let kept = columns.area.peeks.rows(&peek_key(path, false, false));
                assert!(kept.is_some(), "{place:?}: the answer for {path} is kept");
            }
        });
        rig.leave(place, 0);
        assert!(rebuilt(&mut rig) > before, "{place:?}: the reveal builds");
        let names = |names: &[&str]| Some(names.iter().map(|name| name.to_string()).collect());
        assert_eq!(column(&mut rig, Slot::Parent), names(&["files", "home"]));
        assert_eq!(column(&mut rig, Slot::Child), names(&["inside"]));
        rig.done();
    }
}

/// A window resized under a page asks the hidden Grid for nothing; the reveal lays it out once and asks for its rows.
#[gpui::test]
fn a_covered_grid_keeps_its_window_until_the_page_leaves(cx: &mut TestAppContext) {
    // Large enough that the tiles outnumber the rows the small window held.
    const WIDE: (f32, f32) = (5120., 2880.);
    for place in COVERS {
        let mut rig = Rig::new(cx, SIZES[1]);
        rig.view(View::Grid);
        folder(&mut rig, 5000);
        serve(&mut rig, 5000);
        // The grid's size, and how many rows windows it has asked for.
        let grid = |rig: &mut Rig| {
            rig.edit(|shell, _, _| {
                let host = shell.panes[0].as_ref().unwrap();
                let view = &host.grid.as_ref().unwrap().view;
                (view.size, host.pane.requests.sent)
            })
        };
        let small = grid(&mut rig);
        rig.enter(place, 0);
        rig.resize(WIDE.0, WIDE.1);
        assert_eq!(grid(&mut rig), small, "{place:?}: laid out or asked");
        rig.leave(place, 0);
        let wide = grid(&mut rig);
        assert!(wide.0 .0 > small.0 .0, "{place:?}: the reveal lays it out");
        assert_eq!(wide.1, small.1 + 1, "{place:?}: and asks for rows once");
        serve(&mut rig, 5000);
        rig.done();
    }
}

fn file(name: &str, icon: &str) -> RowFacts {
    let mut facts = row(name, false);
    (facts.icon, facts.mode, facts.size) = (icon.into(), 0o100644, 64);
    facts
}

/// A picture the cursor rests on readies the preview worker only while its folder is on screen.
#[gpui::test]
fn a_covered_picture_readies_no_preview_worker(cx: &mut TestAppContext) {
    // A page that opens after the last frame meets the running timer alone, before any frame could stop it.
    for (place, framed) in COVERS
        .map(|place| (place, true))
        .into_iter()
        .chain([(Place::Flash, false)])
    {
        let mut rig = Rig::new(cx, SIZES[2]);
        let rows = ["one.jpg", "two.jpg"].map(|name| file(name, "image-x-generic"));
        let (shell, app) = (rig.shell.clone(), &mut *rig.cx);
        land(&shell, app, "/files", rows.to_vec(), 3);
        rig.cx.simulate_keystrokes("down");
        rig.paint();
        wait(&mut rig, 100);
        let before = jail::warm_calls();
        if framed {
            rig.enter(place, 0);
        } else {
            rig.edit(|shell, window, cx| {
                let _ = shell.show_flash(0, window, cx, |flash| {
                    flash.open_with_image("/files/disk.img")
                });
            });
        }
        for _ in 0..2 {
            wait(&mut rig, 1500);
            assert_eq!(
                jail::warm_calls(),
                before,
                "{place:?} framed {framed}: warmed"
            );
            rig.paint();
        }
        let card = rig.edit(|shell, _, _| shell.quick_look.is_some());
        assert!(!card, "{place:?}: no card is built for a hidden file");
        rig.leave(place, 0);
        wait(&mut rig, 200);
        assert_eq!(
            jail::warm_calls(),
            before + 1,
            "{place:?}: the reveal warms"
        );
        rig.done();
    }
}

/// A local Markdown file is read ahead only while its folder is on screen.
#[gpui::test]
fn a_covered_document_is_not_read_ahead(cx: &mut TestAppContext) {
    // No decoder thread, which would wake this test's scheduler from outside it.
    crate::g2::doc_preview::render::MARKDOWN_INERT.set(true);
    for place in COVERS {
        let mut rig = Rig::new(cx, SIZES[2]);
        let rows = vec![
            file("readme.md", "text-markdown"),
            file("next.txt", "text-plain"),
        ];
        let (shell, app) = (rig.shell.clone(), &mut *rig.cx);
        land(&shell, app, "/files", rows, 3);
        let prepared = |rig: &mut Rig| {
            rig.edit(|shell, _, _| {
                let host = shell.panes[0].as_ref().unwrap();
                host.look_warm.prepared.is_some()
            })
        };
        // The folder's disk is named last, so its read-ahead starts here and not while the rows landed.
        rig.edit(|shell, window, cx| {
            let disk = r#"{"t":"fsinfo","path":"/files","fs":"ext4","free":1000,"class":"local"}"#;
            shell.receive(0, Backend::test_reply_line(disk), window, cx);
        });
        rig.paint();
        wait(&mut rig, 60);
        assert!(
            !prepared(&mut rig),
            "{place:?}: the cursor has not rested yet"
        );
        rig.enter(place, 0);
        for _ in 0..2 {
            wait(&mut rig, 1000);
            rig.paint();
            assert!(!prepared(&mut rig), "{place:?}: read while hidden");
        }
        rig.leave(place, 0);
        wait(&mut rig, 120);
        assert!(prepared(&mut rig), "{place:?}: the reveal reads it ahead");
        rig.done();
    }
}

/// Opens Trash without answering its first read.
fn ask_trash(rig: &mut Rig) {
    rig.edit(|shell, window, cx| {
        shell.mount_trash(window, cx);
        let trash = shell.trash.as_ref().unwrap().pane.clone();
        trash.update(cx, |pane, _| pane.monitor_start = None);
        assert!(shell.trash_action("openTrash", window, cx));
    });
}

/// Trash opened over Flash or the shares takes the keys at once and the pane when it can draw: no folder shows between them.
#[gpui::test]
fn trash_over_a_page_never_shows_the_folder_between_them(cx: &mut TestAppContext) {
    for view in [View::List, View::Columns, View::Grid, View::Dual] {
        for place in [Place::Flash, Place::Shares] {
            for answered in [true, false] {
                let at = format!("{view:?} {place:?} answered {answered}");
                let mut rig = Rig::new(cx, SIZES[2]);
                rig.view(view);
                rig.enter(place, 0);
                let folder = |rig: &mut Rig| {
                    rig.edit(|shell, _, _| shell.panes[0].as_ref().unwrap().drawn_view)
                };
                assert_eq!(folder(&mut rig), None, "{at}: the page hides the folder");
                sent();
                ask_trash(&mut rig);
                for _ in 0..3 {
                    rig.paint();
                    rig.cx.run_until_parked();
                    assert_eq!(folder(&mut rig), None, "{at}: the folder showed through");
                    assert!(rig.shows(place, 0), "{at}: the page waits with Trash");
                    assert!(!rig.shows(Place::Trash, 0), "{at}: Trash has no frame yet");
                    assert_eq!(asks("peek"), [""; 0], "{at}: Columns asked");
                }
                // The page still drawn takes no press, so Trash keeps the keys it was given.
                let pane = rig.geometry().panes[0];
                let middle = point(px(pane.x + pane.width / 2.), px(pane.y + pane.height / 2.));
                rig.cx.simulate_click(middle, Modifiers::none());
                rig.paint();
                rig.edit(|shell, window, cx| {
                    assert_eq!(shell.held_cover(0, cx), Some(Cover::Trash), "{at}");
                    let trash = &shell.trash.as_ref().unwrap().pane.read(cx).focus;
                    assert!(trash.is_focused(window), "{at}: Trash keeps the keys");
                });
                if answered {
                    rig.trash_answer("list", LIST);
                    rig.trash_answer("summary", r#", "bytes":6,"partial":false"#);
                } else {
                    wait(&mut rig, crate::feedback::delay::SHOW_AFTER_MS);
                    rig.paint();
                }
                assert!(rig.shows(Place::Trash, 0), "{at}: Trash takes the pane");
                assert!(!rig.shows(place, 0), "{at}: and the page is gone");
                assert_eq!(folder(&mut rig), None, "{at}: straight from page to page");
                assert_eq!(asks("peek"), [""; 0], "{at}: Columns asked");
                rig.edit(|shell, window, cx| {
                    let trash = &shell.trash.as_ref().unwrap().pane.read(cx).focus;
                    assert!(trash.is_focused(window), "{at}: Trash has the keys");
                });
                rig.leave(Place::Trash, 0);
                assert_eq!(rig.edit(|shell, _, _| shell.cover(0)), None, "{at}");
                assert!(folder(&mut rig).is_some(), "{at}: the folder is back");
                rig.done();
            }
        }
    }
}

/// Trash waiting over a plain folder already owns the pane, so the buttons it turns off are drawn off.
#[gpui::test]
fn the_buttons_dim_as_soon_as_trash_owns_the_pane(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    ask_trash(&mut rig);
    rig.paint();
    assert!(!rig.shows(Place::Trash, 0), "the first read is still out");
    let covered =
        rig.edit(|shell, _, cx| shell.chrome.view.as_ref().unwrap().read(cx).inputs.covered);
    assert!(covered, "a button that does nothing is drawn off");
    rig.done();
}

/// A server asked for before a disk image was opened answers too late to take the pane from it.
#[gpui::test]
fn a_late_server_leaves_a_newer_flash_alone(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.edit(|shell, window, cx| {
        let origin = shell.network_origin(0);
        let _ = shell.show_flash(0, window, cx, |flash| {
            flash.open_with_image("/files/disk.img")
        });
        let shares = Effect::Shares {
            uri: "smb://nas/".into(),
            label: "nas".into(),
            names: vec!["Docs".into()],
            origin,
        };
        shell.network_service(&shares, window, cx);
    });
    rig.draw();
    assert!(rig.shows(Place::Flash, 0), "the newer page stays");
    assert!(
        !rig.shows(Place::Shares, 0),
        "the late answer opens nothing"
    );
    rig.done();
}
