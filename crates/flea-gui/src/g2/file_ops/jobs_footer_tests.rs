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
            assert!(
                dot.bounds.right() <= button.left(),
                "the dot stands outside"
            );
            assert!(
                (f32::from(button.size.width) - jobs.implicit_width).abs() < 1.,
                "the button covers the words alone"
            );
            let hint = painted(cx, handle, "hint");
            let undo = painted(cx, handle, "undo");
            assert_eq!(hint.is_some(), message == Some(Hint::Dismiss));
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

#[gpui::test]
fn status_jobs_control_fits_beside_large_disk_facts_and_undo(cx: &mut TestAppContext) {
    let (backend, _received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    let visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(560.), gpui::px(720.)));
    handle
        .update(cx, |root, _, cx| {
            cx.set_global(crate::presentation::Fonts::from_sources(
                "",
                "",
                "DejaVu Sans Mono".into(),
            ));
            root.shell.update(cx, |shell, cx| {
                shell.launch.settings.data = flea::jsondoc::parse(
                    r#"{"preview":{"thumbnails":"off"},"display":{"textSize":{"mode":20}}}"#,
                )
                .unwrap();
                cx.notify();
            });
        })
        .unwrap();
    start(cx, handle);
    job(cx, handle, 14, COPY);
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));
    for hint in [Hint::Dismiss, Hint::Undo] {
        handle
            .update(cx, |root, _, cx| {
                root.shell.update(cx, |shell, cx| {
                    shell.status_messages(cx, |messages, now| {
                        messages.say(
                            "Copied a long filename to the archive folder",
                            false,
                            "",
                            hint,
                            now,
                        );
                    });
                });
            })
            .unwrap();
        assert!(drawn(cx, handle));
        let (disk, lane) = handle
            .update(cx, |root, _, cx| {
                let footer = root.shell.read(cx).surfaces[0]
                    .footer
                    .as_ref()
                    .unwrap()
                    .read(cx);
                (
                    footer.painted.get("disk").unwrap(),
                    footer.painted.get("lane").unwrap(),
                )
            })
            .unwrap();
        assert!(
            f32::from(disk.bounds.size.width) >= disk.implicit_width,
            "disk facts fit"
        );
        assert!(lane.bounds.right() < disk.bounds.right() - gpui::px(disk.implicit_width));
        let jobs = painted(cx, handle, "jobs").unwrap();
        assert!(jobs.bounds.left() >= lane.bounds.left());
        assert!(jobs.bounds.right() <= lane.bounds.right());
        let notice = painted(cx, handle, if hint == Hint::Undo { "undo" } else { "hint" }).unwrap();
        assert!(
            notice.bounds.left() >= lane.bounds.left(),
            "the leading text must stay in its lane"
        );
        assert!(notice.bounds.right() <= jobs.bounds.left());
        if hint == Hint::Undo {
            assert!(
                f32::from(notice.bounds.size.width) >= notice.implicit_width,
                "Undo fits"
            );
        }
    }
}
