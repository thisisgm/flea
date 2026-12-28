//! A hidden answer wakes neither a waiting tab drop nor an open sheet, and a Trash still loading claims no count.
use super::*;
use crate::{
    g2::settings_pages::SheetView,
    tabs::transfer::{self, PEEK_FIRST},
};
use flea::ui_logic_settings_pages::palette::Eligibility;
use gpui::Entity;

/// Written over an open sheet's sources: reading them again, which every rerank does first, replaces it.
const UNREAD: &str = "/unread";
const EMPTY: &str = r#", "total":0,"start":0,"present":[],"rows":[]"#;

/// What else comes in the batch that brings the hidden answer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Beside {
    Nothing,
    /// An answer that asks for no frame but may have changed what the sheet lists.
    Facts,
    Visible,
}

fn sheet(rig: &mut Rig, palette: bool) -> Entity<SheetView> {
    rig.edit(|shell, window, cx| {
        if palette {
            shell.open_palette(window, cx);
        } else {
            shell.open_sheet(window, cx);
        }
    });
    rig.draw();
    rig.edit(|shell, _, _| shell.settings.sheet.clone().expect("the sheet is open"))
}

fn watched(rig: &mut Rig, sheet: &Entity<SheetView>) -> (Rc<Cell<usize>>, gpui::Subscription) {
    let count = Rc::new(Cell::new(0));
    let heard = Rc::clone(&count);
    let watch = rig
        .cx
        .update(|_, app| app.observe(sheet, move |_, _| heard.set(heard.get() + 1)));
    (count, watch)
}

/// A tab dropped from another window waits for its own folder check: a hidden column's answer neither settles it nor wakes the window.
#[gpui::test]
fn a_hidden_answer_leaves_a_waiting_tab_drop_asleep(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    columns(&mut rig);
    let send = reader(&mut rig);
    rig.enter(Place::Flash, 0);
    rig.edit(|shell, window, cx| {
        let payload = transfer::payload("987654321", "token", "/received", "list", "");
        let now = shell.tab_now();
        assert!(shell.with_tabs(|bar, panes| bar.strip_drop(panes, &payload, 0., now)));
        shell.tabs_changed(window, cx);
    });
    rig.draw();
    let drop = |rig: &mut Rig| {
        rig.edit(|shell, _, _| {
            (
                shell.strip.bar.pending.is_some(),
                shell.strip.tabs[0].count(),
            )
        })
    };
    assert_eq!(drop(&mut rig), (true, 1), "the drop waits for its check");
    let answer = rig.edit(|shell, _, _| child(shell));
    let (count, _watch) = notified(&mut rig);
    send.try_send(answer).unwrap();
    rig.cx.run_until_parked();
    assert!(send.is_empty() && kept(&mut rig), "the answer is stored");
    assert_eq!(drop(&mut rig), (true, 1), "the drop still waits");
    assert_eq!(count.get(), 0, "nothing on screen changed");
    // The check's own answer settles the drop, and an open palette learns of the second tab.
    let palette = sheet(&mut rig, true);
    let several = |rig: &mut Rig| {
        rig.edit(|_, _, cx| {
            let sheet = &palette.read(cx).sheet;
            sheet.eligibility.has(Eligibility::MULTI_TABS)
        })
    };
    assert!(!several(&mut rig));
    let before = count.get();
    let line = format!(
        r#"{{"t":"peeked","path":"/received","first":{PEEK_FIRST},"n":0,"rows":[],"hidden":false,"hiddenLast":false}}"#
    );
    let reply = Event::Peeked(flea::jsondoc::parse(&line).unwrap());
    send.try_send(reply).unwrap();
    rig.cx.run_until_parked();
    assert_eq!(drop(&mut rig), (false, 2), "the drop opens its tab");
    assert!(count.get() > before, "and the window shows it");
    assert!(several(&mut rig), "the palette offers the tab actions");
    rig.done();
}

/// The palette and the shortcuts over Trash read their sources again for a real change, never for a hidden column's answer.
fn sheet_over_trash(palette: bool, cx: &mut TestAppContext) {
    for beside in [Beside::Nothing, Beside::Facts, Beside::Visible] {
        let at = format!("palette {palette}, beside {beside:?}");
        let mut rig = Rig::new(cx, SIZES[2]);
        columns(&mut rig);
        let send = reader(&mut rig);
        rig.enter(Place::Trash, 0);
        let sheet = sheet(&mut rig, palette);
        let answer = rig.edit(|shell, _, cx| {
            sheet.update(cx, |view, _| view.sheet.sources.home = UNREAD.into());
            child(shell)
        });
        let (frames, _shell) = notified(&mut rig);
        let (redraws, _sheet) = watched(&mut rig, &sheet);
        send.try_send(answer).unwrap();
        match beside {
            Beside::Nothing => {}
            Beside::Facts => send.try_send(Event::Paths(Vec::new())).unwrap(),
            Beside::Visible => send.try_send(Event::Reply(Reply::Other)).unwrap(),
        }
        rig.cx.run_until_parked();
        assert!(send.is_empty() && kept(&mut rig), "{at}: it is stored");
        let read = rig.edit(|_, _, cx| sheet.read(cx).sheet.sources.home != UNREAD);
        let quiet = beside == Beside::Nothing;
        assert_eq!(
            (frames.get(), redraws.get(), read),
            (
                usize::from(beside == Beside::Visible),
                usize::from(!quiet),
                !quiet
            ),
            "{at}: frames, sheet redraws, sources read again"
        );
        rig.cx.simulate_keystrokes("escape");
        rig.draw();
        assert!(rig.edit(|shell, _, _| shell.settings.sheet.is_none()));
        rig.leave(Place::Trash, 0);
        assert_eq!(column(&mut rig, Slot::Child), inside(), "{at}: the reveal");
        rig.done();
    }
}

#[gpui::test]
fn a_hidden_answer_leaves_the_palette_over_trash_alone(cx: &mut TestAppContext) {
    sheet_over_trash(true, cx);
}

#[gpui::test]
fn a_hidden_answer_leaves_the_shortcuts_over_trash_alone(cx: &mut TestAppContext) {
    sheet_over_trash(false, cx);
}

/// Trash's strip count, and how many rows stand under it once they may be drawn.
fn count(rig: &mut Rig) -> (Option<String>, usize) {
    let pane = rig.edit(|shell, _, _| shell.trash.as_ref().unwrap().pane.clone());
    pane.update_in(rig.cx, |pane, window, _| {
        let rows = pane.paint.borrow().lines.len();
        let count = pane.strip_count(window).map(|text| text.to_string());
        (count, if pane.presentation_loading { 0 } else { rows })
    })
}

/// Trash left loading by a page that moved to the other Dual pane counts nothing until its reply has settled, however late that is.
fn count_waits(place: Place, side: usize, cx: &mut TestAppContext) {
    for (list, late) in [(LIST, false), (LIST, true), (EMPTY, false), (EMPTY, true)] {
        let empty = list == EMPTY;
        let at = format!("{place:?} from side {side}, empty {empty}, late {late}");
        let mut rig = Rig::new(cx, SIZES[2]);
        rig.view(View::Dual);
        let (backend, _lines) = Backend::test_lines();
        rig.edit(|shell, _, _| shell.panes[1].as_mut().unwrap().backend = Some(backend));
        rig.enter(place, side);
        ask_trash(&mut rig);
        rig.paint();
        take_page(&mut rig, place, 1 - side);
        rig.paint();
        assert!(rig.shows(Place::Trash, side), "{at}: Trash is drawn");
        assert_eq!(count(&mut rig), (None, 0), "{at}: the first frame");
        if late {
            for ms in [crate::feedback::delay::SHOW_AFTER_MS, 100] {
                wait(&mut rig, ms);
                rig.paint();
                assert_eq!(count(&mut rig), (None, 0), "{at}: still reading");
            }
        }
        rig.trash_answer("list", list);
        assert_eq!(count(&mut rig), (None, 0), "{at}: the summary is still out");
        let bytes = if empty { 0 } else { 6 };
        let summary = format!(r#", "bytes":{bytes},"partial":false"#);
        rig.trash_answer("summary", &summary);
        // Reading Trash stays for its minimum once it has shown.
        wait(&mut rig, 1000);
        rig.paint();
        let (text, rows) = count(&mut rig);
        let text = text.expect("a settled Trash counts");
        let (words, held) = if empty { ("0 items", 0) } else { ("1 item", 1) };
        assert!(text.starts_with(words), "{at}: {text}");
        assert_eq!(rows, held, "{at}: the rows come with the count");
        rig.done();
    }
}

#[gpui::test]
fn trash_left_by_flash_counts_nothing_before_its_reply(cx: &mut TestAppContext) {
    for side in [0, 1] {
        count_waits(Place::Flash, side, cx);
    }
}

#[gpui::test]
fn trash_left_by_the_shares_counts_nothing_before_its_reply(cx: &mut TestAppContext) {
    for side in [0, 1] {
        count_waits(Place::Shares, side, cx);
    }
}
