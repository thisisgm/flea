//! The frame a page opens in and the moment it changes sides: the hidden folder stays hidden, asks nothing and wakes nothing.
use super::*;
use crate::{state::Shell, window::columns_tests::host::document};
use std::{cell::Cell, rc::Rc};

#[path = "cover_late_r5.rs"]
mod r5;

const CHILD: &str = "/files/entry-0000";

/// Opens Flash as `show_flash` does but without asking for a frame, so a frame asked for later is somebody else's.
fn cover(rig: &mut Rig) {
    rig.edit(|shell, _, _| {
        let archive = &mut shell.operations.archive;
        archive.flash_side = 0;
        let _ = archive.flash.open_with_image("/files/disk.img");
    });
}

fn uncover(rig: &mut Rig) {
    rig.edit(|shell, _, cx| {
        let _ = shell.operations.archive.flash.close();
        cx.notify();
    });
    rig.paint();
}

/// How often the window was asked to draw since this call.
fn notified(rig: &mut Rig) -> (Rc<Cell<usize>>, gpui::Subscription) {
    let count = Rc::new(Cell::new(0));
    let (heard, shell) = (Rc::clone(&count), rig.shell.clone());
    let watch = rig
        .cx
        .update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
    (count, watch)
}

/// Columns over a folder whose first row, a folder, was asked for and has not answered.
fn columns(rig: &mut Rig) {
    rig.view(View::Columns);
    sent();
    folder(rig, 40);
    let asked = asks("peek").iter().any(|line| line.contains(CHILD));
    assert!(asked, "Columns asked for the cursor's folder");
}

fn child(shell: &Shell) -> Event {
    Event::Peeked(document(shell, CHILD, &[("inside", false)], false))
}

fn kept(rig: &mut Rig) -> bool {
    rig.edit(|shell, _, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        let rows = columns.area.peeks.rows(&peek_key(CHILD, false, false));
        rows.is_some()
    })
}

fn inside() -> Option<Vec<String>> {
    Some(vec!["inside".into()])
}

/// The reader every backend line arrives through, installed over the window's own backend.
fn reader(rig: &mut Rig) -> async_channel::Sender<Event> {
    rig.edit(|shell, window, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        let backend = host.backend.as_ref().unwrap();
        let (send, replies) = (backend.test_output(), backend.replies.clone());
        host.reader = Some(Shell::backend_reader(0, host, replies, window, cx));
        send
    })
}

/// A batch that only fills the hidden columns' store asks for no frame; one visible answer in it asks for one.
#[gpui::test]
fn a_hidden_column_answer_wakes_no_frame(cx: &mut TestAppContext) {
    for mixed in [false, true] {
        let mut rig = Rig::new(cx, SIZES[2]);
        columns(&mut rig);
        let send = reader(&mut rig);
        rig.enter(Place::Flash, 0);
        rig.cx.run_until_parked();
        let answer = rig.edit(|shell, _, _| child(shell));
        let (count, _watch) = notified(&mut rig);
        send.try_send(answer).unwrap();
        if mixed {
            send.try_send(Event::Reply(Reply::Other)).unwrap();
        }
        rig.cx.run_until_parked();
        assert!(send.is_empty() && kept(&mut rig), "the answer is stored");
        assert_eq!(count.get(), usize::from(mixed), "mixed {mixed}: frames");
        uncover(&mut rig);
        assert_eq!(column(&mut rig, Slot::Child), inside(), "mixed {mixed}");
        rig.done();
    }
}

/// An answer that lands in the very update that opens the page builds nothing and asks nothing, though no frame hid Columns yet.
#[gpui::test]
fn an_answer_before_the_first_covered_frame_is_only_kept(cx: &mut TestAppContext) {
    for changed in [false, true] {
        let mut rig = Rig::new(cx, SIZES[2]);
        columns(&mut rig);
        if changed {
            // The folder changed while its answer was out, which owes a second ask once Columns shows.
            let path = CHILD.into();
            rig.edit(|shell, window, cx| shell.receive(0, Event::Changed { path }, window, cx));
        }
        sent();
        let before = rebuilt(&mut rig);
        let built = rig.edit(|shell, window, cx| {
            assert!(shell.show_flash(0, window, cx, |flash| {
                flash.open_with_image("/files/disk.img")
            }));
            let answer = child(shell);
            shell.receive(0, answer, window, cx);
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            columns.area.tracks_rebuilt()
        });
        let work = (built - before, asks("peek"));
        assert_eq!(work, (0, Vec::new()), "changed {changed}: hidden work");
        assert!(kept(&mut rig), "changed {changed}: the answer is stored");
        uncover(&mut rig);
        assert_eq!(column(&mut rig, Slot::Child), inside(), "changed {changed}");
        rig.done();
    }
}

/// The same answer, told apart from the page's own request for a frame, asks for none.
#[gpui::test]
fn an_answer_before_the_first_covered_frame_wakes_no_frame(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    columns(&mut rig);
    let (count, _watch) = notified(&mut rig);
    cover(&mut rig);
    rig.edit(|shell, window, cx| {
        let answer = child(shell);
        shell.receive(0, answer, window, cx);
    });
    assert_eq!(count.get(), 0, "nothing on screen changed");
    uncover(&mut rig);
    assert_eq!(column(&mut rig, Slot::Child), inside());
    rig.done();
}

/// A Columns deadline that falls due after the page opened and before its first frame waits for the reveal.
#[gpui::test]
fn a_deadline_before_the_first_covered_frame_waits(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    // The rig's own folder: Columns has just asked for its neighbours, and none has answered.
    rig.view(View::Columns);
    let wait_ms = rig.edit(|shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let timer = host.columns.as_ref().unwrap().timer.as_ref();
        let (due, _) = timer.expect("a column still out has a deadline");
        due.saturating_sub(host.pane.now())
    });
    sent();
    let before = rebuilt(&mut rig);
    let (count, _watch) = notified(&mut rig);
    cover(&mut rig);
    wait(&mut rig, wait_ms + 1);
    let (due, built) = rig.edit(|shell, _, _| {
        let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
        (columns.timer.is_some(), columns.area.tracks_rebuilt())
    });
    assert_eq!(built, before, "the deadline built hidden columns");
    assert_eq!((due, count.get()), (false, 0), "nothing runs or wakes");
    assert_eq!(asks("peek"), [""; 0], "nothing is asked");
    uncover(&mut rig);
    rig.edit(|shell, window, cx| {
        let rows = [("inside", false)];
        peek(shell, "/files/entry-00", &rows, false, window, cx);
    });
    wait(&mut rig, 1000);
    rig.paint();
    assert_eq!(column(&mut rig, Slot::Child), inside(), "Columns goes on");
    rig.done();
}

/// A switch from Grid that waits for rows asks for none while a page hides the Grid, and finishes once the page leaves.
#[gpui::test]
fn a_covered_grid_finishes_its_switch_at_the_reveal(cx: &mut TestAppContext) {
    const TOTAL: usize = 1000;
    const LAST: usize = TOTAL - 1;
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.view(View::Grid);
    folder(&mut rig, TOTAL);
    serve(&mut rig, TOTAL);
    let last = |rig: &mut Rig| {
        rig.edit(|shell, _, _| shell.panes[0].as_mut().unwrap().pane.cursor = LAST);
    };
    last(&mut rig);
    rig.edit(|shell, window, cx| {
        shell.set_view(View::List, window, cx);
        assert_eq!(shell.view, View::Grid, "the switch waits for its rows");
    });
    rig.cx.simulate_keystrokes("f5");
    let first = rig.edit(|shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        host.pane.swap.pending.as_ref().expect("the reload").first
    });
    cover(&mut rig);
    rig.paint();
    let asked = |rig: &mut Rig| {
        rig.edit(|shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            (shell.view, host.pane.requests.sent)
        })
    };
    let before = asked(&mut rig);
    assert_eq!(before.0, View::Grid, "the switch still waits");
    let (shell, app) = (rig.shell.clone(), &mut *rig.cx);
    land_on(&shell, app, 0, "/files", entries(0..first), TOTAL, 4);
    last(&mut rig);
    rig.paint();
    assert_eq!(asked(&mut rig), before, "covered: asked or switched");
    uncover(&mut rig);
    let ask = rig.edit(|shell, window, cx| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        let ask = pane.requests.outstanding;
        let ask = ask.expect("the reveal asks for the List's rows");
        let rows = Reply::Rows {
            start: ask.start,
            rows: entries(ask.start..(ask.start + ask.count).min(TOTAL)),
            listing: ask.listing,
        };
        let rows = Event::test_answer(rows, pane);
        shell.receive(0, rows, window, cx);
        ask
    });
    assert!((ask.start..ask.start + ask.count).contains(&LAST));
    rig.paint();
    let after = rig.edit(|shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (shell.view, host.drawn_view)
    });
    assert_eq!(after, (View::List, Some(View::List)));
    rig.done();
}

/// Opens Flash or the shares in the `other` pane while they stand in this one, which moves them there.
fn take_page(rig: &mut Rig, place: Place, other: usize) {
    rig.edit(|shell, window, cx| {
        shell.focus_pane(other, cx);
        window.focus(&shell.focus, cx);
        if place == Place::Flash {
            assert!(shell.show_flash(other, window, cx, |flash| {
                flash.open_with_image("/files/disk.img")
            }));
            return;
        }
        let origin = shell.network_origin(other);
        let shares = Effect::Shares {
            uri: "smb://nas/".into(),
            label: "nas".into(),
            names: vec!["Docs".into()],
            origin,
        };
        shell.network_service(&shares, window, cx);
    });
}

/// In Dual, Flash or the shares opened in the other pane leave a side where Trash still waits: that side goes to Trash, not to its folder.
fn page_taken(place: Place, side: usize, cx: &mut TestAppContext) {
    for answered in [true, false] {
        let at = format!("{place:?} from side {side}, answered {answered}");
        let other = 1 - side;
        let mut rig = Rig::new(cx, SIZES[2]);
        rig.view(View::Dual);
        let (backend, _lines) = Backend::test_lines();
        rig.edit(|shell, _, _| shell.panes[1].as_mut().unwrap().backend = Some(backend));
        rig.enter(place, side);
        ask_trash(&mut rig);
        rig.paint();
        rig.cx.run_until_parked();
        let folder =
            |rig: &mut Rig| rig.edit(|shell, _, _| shell.panes[side].as_ref().unwrap().drawn_view);
        assert_eq!(folder(&mut rig), None, "{at}: the page hides the folder");
        assert!(!rig.shows(Place::Trash, side), "{at}: Trash still waits");
        take_page(&mut rig, place, other);
        let settled = |rig: &mut Rig, when: &str| {
            rig.paint();
            rig.cx.run_until_parked();
            assert_eq!(folder(rig), None, "{at}: the folder showed {when}");
            assert!(rig.shows(Place::Trash, side), "{at}: Trash {when}");
            assert!(rig.shows(place, other), "{at}: the page moved {when}");
            rig.edit(|shell, window, cx| {
                assert_eq!(shell.focus_side, other, "{at}: the focus {when}");
                let keys = if place == Place::Flash {
                    shell.flash_has_keys(window, cx)
                } else {
                    let network = shell.rail.as_ref().unwrap().network.as_ref().unwrap();
                    network.shares.read(cx).inside(window, cx)
                };
                assert!(keys, "{at}: the page keeps the keys {when}");
            });
        };
        settled(&mut rig, "before the answer");
        if answered {
            rig.trash_answer("list", LIST);
            rig.trash_answer("summary", r#", "bytes":6,"partial":false"#);
        } else {
            wait(&mut rig, crate::feedback::delay::SHOW_AFTER_MS);
        }
        settled(&mut rig, "after it");
        rig.done();
    }
}

#[gpui::test]
fn flash_taken_from_the_left_pane_leaves_trash_there(cx: &mut TestAppContext) {
    page_taken(Place::Flash, 0, cx);
}

#[gpui::test]
fn flash_taken_from_the_right_pane_leaves_trash_there(cx: &mut TestAppContext) {
    page_taken(Place::Flash, 1, cx);
}

#[gpui::test]
fn shares_taken_from_the_left_pane_leave_trash_there(cx: &mut TestAppContext) {
    page_taken(Place::Shares, 0, cx);
}

#[gpui::test]
fn shares_taken_from_the_right_pane_leave_trash_there(cx: &mut TestAppContext) {
    page_taken(Place::Shares, 1, cx);
}
