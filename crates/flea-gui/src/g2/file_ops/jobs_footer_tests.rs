//! The status bar's Jobs count: its place, its ink, its click and the wait it shares with the Jobs card.
use super::*;
use crate::g2::status_feedback::observe::Text;
use flea::ui_logic_status_feedback::status::Hint;

fn control(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    VisualTestContext::from_window(handle.into(), cx).debug_bounds("fb1-jobs")
}

fn click(cx: &mut TestAppContext, handle: WindowHandle<Root>) {
    let at = control(cx, handle).expect("Jobs control").center();
    VisualTestContext::from_window(handle.into(), cx).simulate_click(at, gpui::Modifiers::none());
}

/// What the status line painted under `name`.
fn painted(cx: &mut TestAppContext, handle: WindowHandle<Root>, name: &str) -> Option<Text> {
    handle
        .update(cx, |root, _, cx| {
            let shell = root.shell.read(cx);
            let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
            footer.message_line().read(cx).painted.get(name)
        })
        .unwrap()
}

/// Whether the count and the Jobs card are drawn; the two must always agree while the card is open.
fn both(cx: &mut TestAppContext, handle: WindowHandle<Root>) -> (bool, bool) {
    let card = drawn(cx, handle);
    (control(cx, handle).is_some(), card)
}

fn job(cx: &mut TestAppContext, handle: WindowHandle<Root>, id: u64, fields: &str) {
    line(
        cx,
        handle,
        &format!(r#"{{"t":"job","job":{{"id":{id},"total":1,{fields}}}}}"#),
    );
}

const COPY: &str = r#""kind":"copy","head":"Copying b.bin","state":"running""#;
const FAILED: &str =
    r#""kind":"copy","head":"Copy failed","state":"failed","reason":"Permission denied""#;
const SEND: &str = r#""kind":"send","provider":"localsend","head":"Sending 1 of 1 to Laptop","totalBytes":4096,"state":"running""#;

#[gpui::test]
fn status_jobs_control_keeps_its_place_and_folds_the_card(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    VisualTestContext::from_window(handle.into(), cx)
        .simulate_resize(gpui::size(gpui::px(560.), gpui::px(700.)));
    start(cx, handle);
    advance(cx, handle, 150);
    let mut place = None;
    // One job, two jobs, then two jobs beside a plain message, one with a hint and one with Undo.
    for (step, (count, message)) in [
        ("1 job", None),
        ("2 jobs", None),
        ("2 jobs", Some(Hint::None)),
        ("2 jobs", Some(Hint::Dismiss)),
        ("2 jobs", Some(Hint::Undo)),
    ]
    .into_iter()
    .enumerate()
    {
        if step == 1 {
            job(cx, handle, 14, COPY);
            drawn(cx, handle);
            let before = painted(cx, handle, "jobs").unwrap().text;
            assert_eq!(before.as_ref(), "1 job", "a second job waits its own time");
            advance(cx, handle, 150);
        }
        if let Some(hint) = message {
            handle
                .update(cx, |root, _, cx| {
                    root.shell.update(cx, |shell, cx| {
                        shell.status_messages(cx, |messages, now| {
                            messages.say("Copied a very long name", false, "", hint, now)
                        })
                    })
                })
                .unwrap();
        }
        assert!(drawn(cx, handle));
        let button = control(cx, handle).expect("Jobs control");
        let jobs = painted(cx, handle, "jobs").unwrap();
        assert_eq!(jobs.text.as_ref(), count);
        let disk = handle
            .update(cx, |root, _, cx| {
                let shell = root.shell.read(cx);
                let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
                footer.painted.get("disk").unwrap()
            })
            .unwrap();
        assert!(jobs.bounds.right() <= disk.bounds.right() - gpui::px(disk.implicit_width));
        let dot = painted(cx, handle, "jobs-dot");
        assert_eq!(dot.is_some(), message.is_some(), "a dot follows a message");
        if let Some(dot) = dot {
            assert_eq!(
                *place.get_or_insert(button),
                button,
                "neither a hint nor Undo moves the count"
            );
            assert!(dot.bounds.right() <= jobs.bounds.left());
            let hint = painted(cx, handle, "hint");
            let undo = painted(cx, handle, "undo");
            assert_eq!(undo.is_some(), message == Some(Hint::Undo));
            for before in hint.into_iter().chain(undo) {
                assert!(before.bounds.right() <= dot.bounds.left());
            }
        }
        click(cx, handle);
        assert!(!drawn(cx, handle));
        assert_eq!(control(cx, handle), Some(button));
        click(cx, handle);
        assert!(drawn(cx, handle));
    }
}

#[gpui::test]
fn status_jobs_control_marks_failed_jobs_and_folds_their_card(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));
    let error = handle
        .update(cx, |root, _, cx| {
            let view = root.shell.read(cx).operation_view(0).unwrap();
            view.read(cx).palette.error_on_surface
        })
        .unwrap();
    assert_ne!(painted(cx, handle, "jobs").unwrap().color, error);
    click(cx, handle);
    job(cx, handle, 14, COPY);
    job(cx, handle, 13, FAILED);
    line(
        cx,
        handle,
        r#"{"t":"transferdone","id":13,"ok":0,"failed":1}"#,
    );
    advance(cx, handle, 250);
    assert!(!drawn(cx, handle), "a failure leaves the card folded");
    let count = painted(cx, handle, "jobs").unwrap();
    assert_eq!(count.text.as_ref(), "1 job", "the running one is counted");
    assert_ne!(count.color, error, "work still runs");
    job(cx, handle, 14, FAILED);
    advance(cx, handle, 250);
    for open in [false, true, false] {
        VisualTestContext::from_window(handle.into(), cx).simulate_keystrokes("escape");
        advance(cx, handle, 250);
        assert_eq!(both(cx, handle), (true, open));
        let count = painted(cx, handle, "jobs").unwrap();
        assert_eq!(count.text.as_ref(), "2 jobs");
        assert_eq!(count.color, error, "only failed jobs remain");
        click(cx, handle);
    }
    line(cx, handle, r#"{"t":"jobs","jobs":[]}"#);
    advance(cx, handle, 250);
    assert_eq!(both(cx, handle), (false, false));
}

#[gpui::test]
fn status_jobs_control_waits_as_long_as_the_card(cx: &mut TestAppContext) {
    for (fields, hold) in [(COPY, 150), (SEND, 500)] {
        let (backend, _received) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        let counters = handle
            .update(cx, |root, _, cx| {
                let shell = root.shell.read(cx);
                let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
                footer.message_line().read(cx).counters.clone()
            })
            .unwrap();
        let timers = counters.timers.get();
        job(cx, handle, 21, fields);
        assert_eq!(both(cx, handle), (false, false), "{hold}: at 0 ms");
        advance(cx, handle, hold - 1);
        assert_eq!(both(cx, handle), (false, false), "{hold}: 1 ms early");
        job(cx, handle, 21, &fields.replace("running", "done"));
        advance(cx, handle, 250);
        assert_eq!(both(cx, handle), (false, false), "{hold}: a quick job");
        job(cx, handle, 22, fields);
        advance(cx, handle, hold - 1);
        assert_eq!(both(cx, handle), (false, false), "{hold}: the next one");
        advance(cx, handle, 1);
        assert_eq!(both(cx, handle), (true, true), "{hold}: on time");
        // Folded, the card draws nothing, and a new job still waits.
        click(cx, handle);
        job(cx, handle, 22, &fields.replace("running", "done"));
        advance(cx, handle, 250);
        job(cx, handle, 23, fields);
        advance(cx, handle, hold - 1);
        assert_eq!(both(cx, handle), (false, false), "{hold}: folded, early");
        advance(cx, handle, 1);
        assert_eq!(both(cx, handle), (true, false), "{hold}: folded, on time");
        assert_eq!(
            counters.timers.get(),
            timers,
            "the card's own timer wakes the count"
        );
        let renders = counters.renders.get();
        advance(cx, handle, 2_000);
        assert_eq!(counters.renders.get(), renders, "nothing wakes it at rest");
    }
}

fn open_footer(cx: &mut TestAppContext, base: u32) -> WindowHandle<Root> {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    VisualTestContext::from_window(handle.into(), cx)
        .simulate_resize(gpui::size(gpui::px(560.), gpui::px(720.)));
    handle
        .update(cx, |root, _, cx| {
            cx.set_global(crate::presentation::Fonts::from_sources(
                "",
                "",
                "DejaVu Sans Mono".into(),
            ));
            root.shell.update(cx, |shell, cx| {
                shell.launch.settings.data = flea::jsondoc::parse(&format!(
                    r#"{{"preview":{{"thumbnails":"off"}},"display":{{"textSize":{{"mode":{base}}}}}}}"#
                ))
                .unwrap();
                cx.notify();
            });
        })
        .unwrap();
    start(cx, handle);
    job(cx, handle, 14, COPY);
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));
    handle
}

fn notice(cx: &mut TestAppContext, handle: WindowHandle<Root>, message: &str, hint: Hint) {
    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.status_messages(cx, |messages, now| {
                    messages.say(message, false, "", hint, now)
                });
            });
        })
        .unwrap();
    assert!(drawn(cx, handle));
}

const MOVED_NOTICE: &str = "Moved draft.txt to Trash";
const COPIED_NOTICE: &str = "Copied the exceptionally long quarterly archive report with all supporting documents and photographs to the shared folder";

#[gpui::test]
fn status_jobs_control_keeps_both_dots_fixed(cx: &mut TestAppContext) {
    for base in [14, 20] {
        let handle = open_footer(cx, base);
        let mut undo_anchor = None;
        for message in [MOVED_NOTICE, COPIED_NOTICE] {
            notice(cx, handle, message, Hint::Undo);
            for id in ["undo-dot", "jobs-dot"] {
                let dot = painted(cx, handle, id).unwrap();
                assert_eq!(
                    f32::from(dot.bounds.size.width),
                    (dot.implicit_width * 3.).ceil(),
                    "{id} at text size {base}"
                );
            }
            let undo = painted(cx, handle, "undo").unwrap();
            assert_eq!(*undo_anchor.get_or_insert(undo.bounds), undo.bounds);
        }
    }
}

#[gpui::test]
fn status_jobs_control_shows_dismiss_hint_whole_or_omits_it(cx: &mut TestAppContext) {
    for base in [14, 20] {
        let handle = open_footer(cx, base);
        notice(cx, handle, "Selection copied", Hint::Dismiss);
        assert!(painted(cx, handle, "hint").is_none(), "narrow size {base}");
        VisualTestContext::from_window(handle.into(), cx)
            .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
        assert!(drawn(cx, handle));
        let hint = painted(cx, handle, "hint").unwrap();
        assert!(hint.text.ends_with("esc dismisses"));
        assert!(f32::from(hint.bounds.size.width) >= hint.implicit_width);
    }
}

#[gpui::test]
fn status_jobs_control_leaves_room_for_the_undo_notice(cx: &mut TestAppContext) {
    let handle = open_footer(cx, 20);
    assert_undo_notices_fit(cx, handle, "1,000 items");
}

#[gpui::test]
fn status_jobs_control_leaves_room_for_the_undo_notice_with_a_selection(cx: &mut TestAppContext) {
    let handle = open_footer(cx, 20);
    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                let host = shell.panes[0].as_mut().unwrap();
                assert_eq!(host.pane.held.total, 1_000);
                assert!(!host.pane.held.row(0).unwrap().dir);
                host.selected.push(0);
                cx.notify();
            });
        })
        .unwrap();
    assert_undo_notices_fit(cx, handle, "1 selected");
    VisualTestContext::from_window(handle.into(), cx)
        .simulate_resize(gpui::size(gpui::px(1280.), gpui::px(800.)));
    assert!(drawn(cx, handle));
    handle
        .update(cx, |root, _, cx| {
            let footer = root.shell.read(cx).surfaces[0]
                .footer
                .as_ref()
                .unwrap()
                .read(cx);
            let counts = footer.painted.get("counts").unwrap();
            assert!(counts.text.starts_with("1 of 1,000 selected"));
            assert!(f32::from(counts.bounds.size.width) >= counts.implicit_width);
        })
        .unwrap();
}

fn assert_undo_notices_fit(cx: &mut TestAppContext, handle: WindowHandle<Root>, expected: &str) {
    let mut anchor = None;
    for (message, verb) in [(MOVED_NOTICE, "Moved"), (COPIED_NOTICE, "Copied")] {
        notice(cx, handle, message, Hint::Undo);
        let primary = painted(cx, handle, "primary").expect("the notice shows its operation");
        assert!(primary.text.starts_with(verb));
        assert!(
            f32::from(primary.bounds.size.width) >= 72.,
            "room to read {verb}"
        );
        let undo = painted(cx, handle, "undo").unwrap();
        let jobs = painted(cx, handle, "jobs").unwrap();
        assert_eq!(undo.text.as_ref(), "z undoes");
        assert_eq!(jobs.text.as_ref(), "2 jobs");
        for control in [&undo, &jobs] {
            assert!(f32::from(control.bounds.size.width) >= control.implicit_width);
        }
        let (counts, disk, lane) = handle
            .update(cx, |root, _, cx| {
                let footer = root.shell.read(cx).surfaces[0]
                    .footer
                    .as_ref()
                    .unwrap()
                    .read(cx);
                (
                    footer.painted.get("counts").unwrap(),
                    footer.painted.get("disk").unwrap(),
                    footer.painted.get("lane").unwrap(),
                )
            })
            .unwrap();
        let positions = (undo.bounds, jobs.bounds, disk.bounds);
        assert_eq!(*anchor.get_or_insert(positions), positions);
        assert_eq!(counts.text.as_ref(), expected);
        assert!(f32::from(counts.bounds.size.width) >= counts.implicit_width);
        assert_eq!(disk.text.as_ref(), "1.1 GB free");
        assert!(f32::from(disk.bounds.size.width) >= disk.implicit_width);
        assert!(lane.bounds.right() < disk.bounds.right() - gpui::px(disk.implicit_width));
        for part in [primary, undo, jobs] {
            assert!(counts.bounds.left() + gpui::px(counts.implicit_width) < part.bounds.left());
            assert!(part.bounds.left() >= lane.bounds.left());
            assert!(part.bounds.right() <= lane.bounds.right());
        }
    }
}

#[gpui::test]
fn status_jobs_control_plate_has_symmetric_side_padding(cx: &mut TestAppContext) {
    for base in [14, 20] {
        let handle = open_footer(cx, base);
        notice(cx, handle, "Selection copied", Hint::Dismiss);
        let plate = control(cx, handle).unwrap();
        let label = painted(cx, handle, "jobs").unwrap().bounds;
        let left = label.left() - plate.left();
        let right = plate.right() - label.right();
        assert!(left >= gpui::px(4.), "left clearance at text size {base}");
        assert_eq!(left, right, "symmetric clearance at text size {base}");
        assert!(plate.size.height >= gpui::px(crate::controls::HIT_MIN));
    }
}

#[path = "jobs_footer_locale_tests.rs"]
mod locale_tests;
