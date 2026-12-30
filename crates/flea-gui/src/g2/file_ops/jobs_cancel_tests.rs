//! Escape reaches the listing, and only Stop can send the chosen job's cancellation.
use super::*;

pub(super) fn key(cx: &mut TestAppContext, handle: WindowHandle<Root>, name: &str) {
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_keystrokes(name);
    visual.run_until_parked();
}

pub(super) fn cancel(cx: &mut TestAppContext, handle: WindowHandle<Root>, selector: &'static str) {
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.run_until_parked_with_frame();
    let block = visual.debug_bounds(selector).expect("job block is painted");
    let at = gpui::point(block.right() - gpui::px(5.), block.bottom() - gpui::px(10.));
    let mods = gpui::Modifiers::default();
    visual.simulate_mouse_move(at, None, mods);
    visual.simulate_mouse_down(at, gpui::MouseButton::Left, mods);
    visual.simulate_mouse_up(at, gpui::MouseButton::Left, mods);
    visual.run_until_parked();
}

pub(super) fn confirm_open(cx: &mut TestAppContext, handle: WindowHandle<Root>) -> bool {
    let mut window = VisualTestContext::from_window(handle.into(), cx);
    window.run_until_parked_with_frame();
    window.debug_bounds("op1-scrim").is_some()
}

#[gpui::test]
fn escape_with_jobs_dismisses_the_filter_and_selection(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_named(cx, backend);
    start(cx, handle);
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));

    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                *shell.panes[0].as_mut().unwrap().selected = vec![0];
                cx.notify();
            });
        })
        .unwrap();
    key(cx, handle, "escape");
    assert!(received().is_none(), "Escape must send no job cancellation");
    assert!(
        handle
            .update(cx, |root, _, cx| {
                root.shell.read(cx).panes[0]
                    .as_ref()
                    .unwrap()
                    .selected
                    .is_empty()
            })
            .unwrap(),
        "Escape must clear the selection"
    );

    key(cx, handle, "/");
    let filtering = |cx: &mut TestAppContext| {
        handle
            .update(cx, |root, _, cx| {
                root.shell.read(cx).panes[0]
                    .as_ref()
                    .unwrap()
                    .filter
                    .owner
                    .typing()
            })
            .unwrap()
    };
    assert!(filtering(cx));
    key(cx, handle, "escape");
    assert!(received().is_none(), "Escape must send no job cancellation");
    assert!(!filtering(cx), "Escape must close the filter");
    assert!(drawn(cx, handle), "the job is still running");
}

#[gpui::test]
fn jobs_cancel_defaults_to_keep_running(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    advance(cx, handle, 150);

    for dismissal in ["enter", "escape"] {
        cancel(cx, handle, "op1-job-13");
        assert!(received().is_none(), "Cancel must await confirmation");
        assert!(confirm_open(cx, handle));
        handle
            .update(cx, |root, window, cx| {
                let shell = root.shell.read(cx);
                let overlay = shell.overlay.as_ref().unwrap().read(cx);
                assert_eq!(
                    overlay.frame.part("title").unwrap().text,
                    "Stop this operation?"
                );
                assert!(overlay.focus_handle().unwrap().is_focused(window));
            })
            .unwrap();

        key(cx, handle, dismissal);
        assert!(!confirm_open(cx, handle));
        assert!(drawn(cx, handle));
        assert!(
            received().is_none(),
            "{dismissal} must keep the job running"
        );
        assert!(handle
            .update(cx, |root, window, cx| root
                .shell
                .read(cx)
                .focus
                .is_focused(window))
            .unwrap());
    }
}

#[gpui::test]
fn completed_target_closes_its_confirmation_while_the_next_job_runs(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":14,"kind":"copy","head":"Copying b.bin","state":"running"}}"#,
    );
    advance(cx, handle, 150);
    cancel(cx, handle, "op1-job-13");
    assert!(confirm_open(cx, handle));
    key(cx, handle, "tab");

    // The producer's terminal row arrives before the copy receipt releases the held Jobs row.
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copied a.bin","state":"done"}}"#,
    );
    cx.run_until_parked_with_frame();
    assert!(
        !confirm_open(cx, handle),
        "a terminal row closes its confirmation"
    );
    assert!(drawn(cx, handle));
    assert!(received().is_none());

    cancel(cx, handle, "op1-job-14");
    assert!(confirm_open(cx, handle));
    key(cx, handle, "enter");
    assert!(!confirm_open(cx, handle));
    assert!(
        received().is_none(),
        "the next job has its own safe default"
    );
}

#[gpui::test]
fn jobs_stop_uses_the_existing_active_transfer_route(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    start(cx, handle);
    advance(cx, handle, 150);
    cancel(cx, handle, "op1-job-13");
    assert!(received().is_none());
    key(cx, handle, "tab");
    key(cx, handle, "enter");
    assert!(!confirm_open(cx, handle));
    assert_eq!(
        received().as_deref(),
        Some(r#"{"c":"transfercancel","id":13}"#)
    );
    assert!(received().is_none());
}
