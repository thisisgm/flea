//! Cancellation eligibility, live confirmation and keyboard entry through the rendered window.
use super::{
    jobs_cancel_tests::{cancel, confirm_open, key},
    *,
};

#[gpui::test]
fn jobs_r2_writing_closes_confirmation_and_restores_focus(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    advance(cx, handle, 150);
    cancel(cx, handle, "op1-job-13");
    assert!(confirm_open(cx, handle));
    key(cx, handle, "tab");
    line(cx, handle, WRITING);
    cx.run_until_parked();
    assert!(
        !confirm_open(cx, handle),
        "writing must close the confirmation"
    );
    assert!(handle
        .update(cx, |root, window, cx| root
            .shell
            .read(cx)
            .focus
            .is_focused(window))
        .unwrap());
    assert!(received().is_none());
}

const WRITING: &str = r#"{"t":"transferprogress","id":13,"phase":"writing","drive":"USB"}"#;

#[gpui::test]
fn jobs_r2_writing_refuses_both_transfers_and_keeps_other_jobs_stoppable(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    line(
        cx,
        handle,
        r#"{"t":"transferstarted","id":14,"n":1,"moving":true}"#,
    );
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":14,"kind":"move","head":"Moving b.bin","state":"running","done":0,"total":1}}"#,
    );
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":15,"kind":"compress","head":"Compressing c.bin","state":"running","done":0,"total":1}}"#,
    );
    advance(cx, handle, 150);
    cx.run_until_parked_with_frame();
    let bounds = VisualTestContext::from_window(handle.into(), cx)
        .debug_bounds("op1-job-13")
        .unwrap();
    line(cx, handle, WRITING);
    line(
        cx,
        handle,
        r#"{"t":"transferprogress","id":14,"phase":"writing","drive":"NAS"}"#,
    );
    assert!(drawn(cx, handle));
    assert_eq!(
        VisualTestContext::from_window(handle.into(), cx).debug_bounds("op1-job-13"),
        Some(bounds)
    );
    let writing_dialogs = ["op1-job-13", "op1-job-14"].map(|selector| {
        cancel(cx, handle, selector);
        let opened = confirm_open(cx, handle);
        if opened {
            key(cx, handle, "escape");
        }
        assert!(received().is_none());
        opened
    });
    cancel(cx, handle, "op1-job-15");
    assert!(confirm_open(cx, handle));
    key(cx, handle, "tab");
    key(cx, handle, "enter");
    let text = received().expect("the unrelated archive can still be stopped");
    let cmd = flea::jsondoc::parse(&text).unwrap();
    assert_eq!(cmd.get("c").and_then(|v| v.as_str()), Some("jobs"));
    assert_eq!(cmd.get("op").and_then(|v| v.as_str()), Some("cancel"));
    assert_eq!(cmd.get("id").and_then(|v| v.as_f64()), Some(15.));
    assert!(received().is_none());
    assert_eq!(
        writing_dialogs,
        [false, false],
        "both writing transfers must refuse Cancel"
    );
}

fn assert_stop_heading(cx: &mut TestAppContext, handle: WindowHandle<Root>, head: &str) {
    use super::super::{model::Dialog, press::StopButton};
    use flea::jsondoc::{self, Json};
    drawn(cx, handle);
    handle
        .update(cx, |root, window, cx| {
            let overlay = root.shell.read(cx).overlay.as_ref().unwrap().read(cx);
            assert_eq!(
                overlay.drawn_dialog(),
                Some(&Dialog::StopJob {
                    id: 13,
                    head: head.into(),
                    focus: StopButton::Stop
                })
            );
            assert!(overlay.focus_handle().unwrap().is_focused(window));
            let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
            assert!(
                nodes.iter().any(|(_, node)| {
                    let Some(aria) = node.get("aria") else {
                        return false;
                    };
                    aria.get("role").and_then(Json::as_str) == Some("Dialog")
                        && aria.get("description").and_then(Json::as_str) == Some(head)
                }),
                "{tree:?}"
            );
        })
        .unwrap();
}

#[gpui::test]
fn jobs_r2_dialog_tracks_the_matching_job_without_moving_focus(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_named(cx, backend);
    VisualTestContext::from_window(handle.into(), cx).simulate_accessibility_activation();
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","state":"running","at":1,"done":0,"total":3,"target":"NAS"}}"#,
    );
    advance(cx, handle, 150);
    cancel(cx, handle, "op1-job-13");
    key(cx, handle, "tab");
    assert_stop_heading(cx, handle, "Copying 1 of 3 to NAS");
    line(
        cx,
        handle,
        r#"{"t":"jobs","jobs":[{"id":13,"kind":"copy","state":"running","at":2,"done":1,"total":3,"target":"NAS"}]}"#,
    );
    assert_stop_heading(cx, handle, "Copying 2 of 3 to NAS");
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":14,"kind":"copy","state":"running","at":3,"done":2,"total":3,"target":"USB"}}"#,
    );
    assert_stop_heading(cx, handle, "Copying 2 of 3 to NAS");
    key(cx, handle, "escape");
    assert!(!confirm_open(cx, handle));
    assert!(received().is_none());

    cancel(cx, handle, "op1-job-13");
    assert!(confirm_open(cx, handle));
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","state":"done","done":3,"total":3}}"#,
    );
    cx.run_until_parked();
    assert!(!confirm_open(cx, handle));
    assert!(received().is_none());
}

#[gpui::test]
fn jobs_r2_dialog_tracks_a_queued_job_when_it_starts(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_named(cx, backend);
    VisualTestContext::from_window(handle.into(), cx).simulate_accessibility_activation();
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","state":"waiting","at":0,"done":0,"total":3,"target":"NAS"}}"#,
    );
    advance(cx, handle, 150);
    cancel(cx, handle, "op1-job-13");
    key(cx, handle, "tab");
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","state":"running","at":1,"done":0,"total":3,"target":"NAS"}}"#,
    );
    assert_stop_heading(cx, handle, "Copying 1 of 3 to NAS");
    key(cx, handle, "escape");
    assert!(received().is_none());
}

#[gpui::test]
fn jobs_r2_palette_stops_only_an_eligible_job(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_named(cx, backend);
    let mut cancelled = || {
        std::iter::from_fn(&mut received).any(|text| {
            let cmd = flea::jsondoc::parse(&text).unwrap();
            let verb = cmd.get("c").and_then(|v| v.as_str());
            verb == Some("transfercancel")
                || (verb == Some("jobs")
                    && cmd.get("op").and_then(|v| v.as_str()) == Some("cancel"))
        })
    };
    let offered = |cx: &mut TestAppContext| {
        handle
            .update(cx, |root, _, cx| {
                let view = root
                    .shell
                    .read(cx)
                    .settings
                    .sheet
                    .as_ref()
                    .expect("palette is open");
                let sheet = &view.read(cx).sheet;
                assert!(sheet.is_palette());
                sheet.ranked.iter().any(|row| {
                    row.label.resolve(&sheet.catalog) == "Stop running operation" && !row.disabled
                })
            })
            .unwrap()
    };
    key(cx, handle, "ctrl-shift-p");
    assert!(!offered(cx));
    key(cx, handle, "escape");

    start(cx, handle);
    advance(cx, handle, 150);
    key(cx, handle, "ctrl-shift-p");
    assert!(offered(cx), "the running job must have a keyboard action");
    key(
        cx,
        handle,
        "s t o p space r u n n i n g space o p e r a t i o n",
    );
    key(cx, handle, "enter");
    assert!(confirm_open(cx, handle));
    assert!(!cancelled(), "the palette only opens the prompt");
    key(cx, handle, "enter");
    assert!(!confirm_open(cx, handle));
    assert!(!cancelled(), "Keep running has initial focus");

    key(cx, handle, "ctrl-shift-p");
    assert!(offered(cx));
    line(cx, handle, WRITING);
    cx.run_until_parked();
    assert!(
        !offered(cx),
        "the open palette must retire the action during writing"
    );
    key(cx, handle, "escape");
    key(cx, handle, "ctrl-shift-p");
    assert!(!offered(cx));
}
