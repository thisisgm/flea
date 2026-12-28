//! What opens over the panes keeps clear of the footer, and what a bar holds stays inside it.
use super::{
    overlap,
    rig::{Place, Rig, Sidebar, SIZES},
};
use crate::{
    g2::file_search::strip::GAP,
    path::suggestions::Suggestion,
    window::{startup::View, u07_tests::read},
};
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{Bounds, Pixels, TestAppContext};

fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
    ]
    .map(f32::from)
}

/// A refusal, whose detail opens the footer by at least one line.
fn say_detail(rig: &mut Rig, detail: Option<&str>) {
    let Some(detail) = detail else {
        return;
    };
    let closed = rig.geometry().status.height;
    let detail = detail.to_owned();
    rig.edit(|shell, _, cx| {
        shell.status_messages(cx, |messages, now| {
            messages.say("Copy failed.", true, &detail, Hint::None, now)
        })
    });
    rig.draw();
    let open = rig.geometry().status.height;
    assert!(
        open > closed,
        "the footer opens for its detail: {closed} to {open}"
    );
}

fn run_job(rig: &mut Rig) {
    rig.edit(|shell, window, cx| {
        shell.open_overlay_copy_to(false, "/files", window, cx);
        shell.overlay.as_ref().unwrap().update(cx, |overlay, cx| {
            overlay.model.dialog = None;
            assert!(overlay.line(r#"{"t":"job","job":{"id":12,"kind":"copy","head":"Copying 10 of 18 to NAS","file":"a.bin","done":9,"total":18,"bytes":5300000,"totalBytes":9700000,"itemBytes":458300,"rate":1100000,"left":4,"state":"running","reason":"","output":[],"undo":false,"cancelled":false},"unfinished":1}"#, cx));
        });
    });
    rig.draw();
    rig.cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(400));
    rig.cx.run_until_parked();
    rig.draw();
}

const DETAILS: [Option<&str>; 3] = [
    None,
    Some("rsync: write failed on a.bin"),
    Some("rsync: write failed on /mnt/nas/a.bin: No space left on device (28), and the rest of the copy was not started because the folder it belongs to could not be read"),
];

/// Negative control 9: the Jobs card stands above the footer, with its error detail open and closed.
#[gpui::test]
fn control_09_the_jobs_card_clears_the_open_status_detail(cx: &mut TestAppContext) {
    for window in SIZES {
        for detail in DETAILS {
            let mut rig = Rig::new(cx, window);
            run_job(&mut rig);
            say_detail(&mut rig, detail);
            for text in 9..=20 {
                rig.text(text);
                let status = rig.geometry().status.y;
                let card = rig.cx.debug_bounds("op1-jobs-scroll");
                let card = rect(card.expect("the Jobs card"));
                assert!(
                    card[1] + card[3] <= status + 0.01,
                    "{window:?} text {text} {detail:?}: the card ends at {} and the footer starts at {status}",
                    card[1] + card[3]
                );
            }
            rig.done();
        }
    }
}

/// The open Trash menu takes a press on the Jobs card: it stands over the card and closes first.
#[gpui::test]
fn the_trash_menu_stands_over_the_jobs_card(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    run_job(&mut rig);
    rig.enter(Place::Trash, 0);
    rig.cx.simulate_keystrokes("m");
    rig.draw();
    let open = |rig: &mut Rig| {
        let shell = rig.shell.clone();
        read(&shell, rig.cx, "contextMenuVisible", &[]) == "true"
    };
    assert!(open(&mut rig), "m opens the Trash menu");
    let card = rig
        .cx
        .debug_bounds("op1-jobs-scroll")
        .expect("the Jobs card");
    rig.cx
        .simulate_click(card.center(), gpui::Modifiers::none());
    rig.draw();
    assert!(
        !open(&mut rig),
        "the press reached the Jobs card under the menu"
    );
    rig.done();
}

/// Negative control 10: a detail line is never shorter than the glyphs it holds.
#[gpui::test]
fn control_10_a_status_detail_line_holds_its_caption(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[3]);
    say_detail(&mut rig, DETAILS[1]);
    for text in 9..=20 {
        rig.text(text);
        let caption = rig.edit(|shell, _, _| f32::from(shell.active_typeface().caption));
        let line = rig.cx.debug_bounds("fb1-detail-text").expect("the detail");
        let height = f32::from(line.size.height);
        assert!(
            height >= caption * 1.25,
            "text {text}: a {height} px line for a {caption} px caption"
        );
    }
    rig.done();
}

/// The folder jump under the path field ends above the footer, open detail included.
#[gpui::test]
fn the_shell_path_popup_clears_the_open_status_detail(cx: &mut TestAppContext) {
    for window in [SIZES[0], SIZES[2]] {
        for detail in DETAILS {
            let mut rig = Rig::new(cx, window);
            say_detail(&mut rig, detail);
            for text in 9..=20 {
                rig.text(text);
                let view = rig
                    .edit(|shell, _, cx| shell.chrome.view.as_ref().unwrap().read(cx).path.clone());
                view.update_in(rig.cx, |view, window, cx| {
                    view.open(window, cx);
                    view.jump.entries = vec![Suggestion::default(); 60];
                    cx.notify();
                });
                rig.draw();
                let popup = view
                    .read_with(rig.cx, |view, _| view.paint.borrow().popup)
                    .expect("the popup is drawn");
                let geometry = rig.geometry();
                let at = format!("{window:?} text {text} {detail:?}");
                assert!(
                    popup.y >= geometry.chrome.y + geometry.chrome.height,
                    "{at}: the popup starts at {} inside the toolbar",
                    popup.y
                );
                assert!(
                    popup.y + popup.height <= geometry.status.y,
                    "{at}: the popup ends at {} and the footer starts at {}",
                    popup.y + popup.height,
                    geometry.status.y
                );
            }
            rig.done();
        }
    }
}

/// The search strip at every size and text: the query, the scope, the count and the way out never share a pixel.
#[gpui::test]
fn a_search_strip_never_overlaps_or_leaves_its_pane(cx: &mut TestAppContext) {
    for window in SIZES {
        let mut rig = Rig::new(cx, window);
        for sidebar in [Sidebar::Docked, Sidebar::Hidden] {
            rig.sidebar(sidebar);
            for text in 9..=20 {
                rig.text(text);
                for view in [View::List, View::Columns, View::Grid, View::Dual] {
                    rig.view(view);
                    rig.enter(Place::Search, 0);
                    for query in [
                        "",
                        "report",
                        "a query much longer than the smallest pane can ever hold",
                    ] {
                        let at = format!("{window:?} {sidebar:?} text {text} {view:?} {query:?}");
                        assert_search_strip(&mut rig, query, &at);
                    }
                    rig.leave(Place::Search, 0);
                }
            }
        }
        rig.done();
    }
}

fn assert_search_strip(rig: &mut Rig, query: &str, at: &str) {
    let query = query.to_owned();
    rig.edit(|shell, _, cx| {
        let host = shell.panes[0].as_mut().unwrap();
        host.search.owner.session.query = query.clone();
        host.search.owner.session.total = 12;
        host.search.owner.session.running = false;
        let mut entry = host.search.owner.entry.borrow_mut();
        let all = 0..entry.text.len();
        entry.replace(Some(all), &query);
        drop(entry);
        cx.notify();
    });
    rig.draw();
    let pane = rig.geometry().panes[0];
    rig.edit(|shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let strip = host.search.strip.borrow();
        let bounds = strip.bounds.expect("the strip is laid out");
        let prepared = strip.prepared.as_ref().expect("the strip is shaped");
        let boxes = prepared.boxes;
        let run = |run: &gpui::GlyphRun| f32::from(run.line().width);
        let top = f32::from(bounds.top());
        let height = f32::from(bounds.size.height);
        let left = f32::from(bounds.left());
        // The query's own box as the frame drew it: its glyphs, or the field that clips them.
        let field = strip.edit.bounds.get().expect("the query is a live field");
        let drawn = f32::from(field.size.width).min(run(&prepared.query));
        let parts = [
            ("query", boxes.query_x, drawn),
            (
                "scope",
                boxes.scope_x,
                run(&prepared.scope).min(boxes.scope_w),
            ),
            ("count", boxes.note_x, run(&prepared.note)),
            ("way out", boxes.way_x, run(&prepared.way_out)),
        ]
        .map(|(name, x, width)| (name, [left + x, top, width, height]));
        for (index, (name, a)) in parts.iter().enumerate() {
            for (other, b) in &parts[index + 1..] {
                assert_eq!(overlap(*a, *b), 0., "{at}: {name} {a:?} over {other} {b:?}");
            }
            assert!(
                a[2] == 0. || a[0] + a[2] <= pane.x + pane.width + 0.01,
                "{at}: {name} {a:?} leaves the pane {pane:?}"
            );
        }
        assert!(
            ["12 found", "12", ""].contains(&prepared.note_text.as_str()),
            "{at}: the count reads {:?}",
            prepared.note_text
        );
        let count = parts[2].1;
        assert!(
            count[2] == 0. || count[0] + count[2] + GAP * 0.5 <= parts[3].1[0],
            "{at}: the count touches the way out"
        );
    });
}
