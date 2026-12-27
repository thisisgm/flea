//! A retried copy has a Jobs row but no second transferstarted record.
use super::{
    jobs_cancel_tests::{cancel, confirm_open, key},
    *,
};
use flea::{jsondoc::Json, ui_logic_file_ops::jobs};
use std::cell::Cell;

const RUNNING: &str = r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copying a.bin","state":"running","done":0,"total":1}}"#;
const WRITING: &str = r#"{"t":"transferprogress","id":13,"phase":"writing","drive":"USB"}"#;

#[gpui::test]
fn jobs_r3_untracked_writing_dismisses_stop(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    line(cx, handle, RUNNING);
    advance(cx, handle, 150);
    cancel(cx, handle, "op1-job-13");
    assert!(confirm_open(cx, handle));
    key(cx, handle, "tab");
    handle
        .update(cx, |root, _, cx| {
            use super::super::{model::Dialog, press::StopButton};
            let overlay = root.shell.read(cx).overlay.as_ref().unwrap().read(cx);
            assert!(matches!(
                overlay.drawn_dialog(),
                Some(Dialog::StopJob {
                    focus: StopButton::Stop,
                    ..
                })
            ));
        })
        .unwrap();
    line(cx, handle, WRITING);
    cx.run_until_parked();
    assert!(
        !confirm_open(cx, handle),
        "writing must dismiss Stop even without a transfer start"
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

fn ipc_cancel(cx: &mut TestAppContext, handle: WindowHandle<Root>) -> (bool, String) {
    use crate::ipc::server::Event;
    use flea::ipc::wire::Request;
    handle
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                let (answer, reply) = std::sync::mpsc::sync_channel(1);
                shell.ipc(
                    Event::Call {
                        request: Request::Call {
                            target: "flea".into(),
                            function: "statusActivityState".into(),
                            arguments: vec![],
                        },
                        answer,
                    },
                    window,
                    cx,
                );
                let reply = reply.try_recv().unwrap().reply;
                assert_eq!(reply.code, 0);
                let state = flea::jsondoc::parse(reply.stdout.trim()).unwrap();
                let cancel = state.get("transferCard").unwrap().get("cancel").unwrap();
                (
                    cancel.get("enabled").and_then(Json::as_bool).unwrap(),
                    cancel.get("centre").and_then(Json::as_str).unwrap().into(),
                )
            })
        })
        .unwrap()
}

#[gpui::test]
fn jobs_r3_untracked_writing_disables_cancel_and_palette(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let handle = open_with(cx, backend);
    line(cx, handle, RUNNING);
    advance(cx, handle, 150);
    assert!(drawn(cx, handle));
    let (enabled, centre) = ipc_cancel(cx, handle);
    assert!(enabled && !centre.is_empty());

    line(cx, handle, WRITING);
    line(cx, handle, RUNNING);
    assert!(drawn(cx, handle));
    let writing = ipc_cancel(cx, handle);
    cancel(cx, handle, "op1-job-13");
    let opened = confirm_open(cx, handle);
    if opened {
        key(cx, handle, "escape");
    }
    key(cx, handle, "ctrl-shift-p");
    let offered = handle
        .update(cx, |root, _, cx| {
            let shell = root.shell.read(cx);
            let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
            assert!(sheet.is_palette());
            sheet.ranked.iter().any(|row| {
                row.label.resolve(&sheet.catalog) == "Stop running operation" && !row.disabled
            })
        })
        .unwrap();
    assert_eq!(
        (writing, opened, offered),
        ((false, centre), false, false),
        "writing must disable the painted Cancel and remove the palette action"
    );
    assert!(std::iter::from_fn(&mut received).all(|text| {
        let cmd = flea::jsondoc::parse(&text).unwrap();
        cmd.get("op").and_then(Json::as_str) != Some("cancel")
            && cmd.get("c").and_then(Json::as_str) != Some("transfercancel")
    }));
}

#[gpui::test]
fn jobs_r3_retried_copy_writing_keeps_other_jobs_stoppable(cx: &mut TestAppContext) {
    let (backend, mut received) = Backend::test_operation_channel();
    let mut job_request = || {
        std::iter::from_fn(&mut received).find(|text| {
            let cmd = flea::jsondoc::parse(text).unwrap();
            matches!(
                cmd.get("c").and_then(Json::as_str),
                Some("jobs" | "transfercancel")
            )
        })
    };
    let handle = open_with(cx, backend);
    start(cx, handle);
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":13,"kind":"copy","state":"failed","reason":"Permission denied","done":0,"total":1}}"#,
    );
    line(
        cx,
        handle,
        r#"{"t":"transferdone","id":13,"ok":0,"failed":1}"#,
    );
    advance(cx, handle, 150);
    handle
        .update(cx, |root, _, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.operation_view(0).unwrap().update(cx, |overlay, _| {
                    assert!(!overlay.model.wire.transfer.running);
                    overlay.model.press(
                        &overlay.catalog,
                        super::super::press::Press::Job(13, jobs::Action::Retry),
                    );
                });
                shell.flush_operations(0, cx);
            });
        })
        .unwrap();
    assert_eq!(
        job_request().as_deref(),
        Some(jobs::request("retry", 13).as_str())
    );
    line(cx, handle, RUNNING);
    line(
        cx,
        handle,
        r#"{"t":"job","job":{"id":15,"kind":"compress","head":"Compressing b.bin","state":"running","done":0,"total":1}}"#,
    );
    advance(cx, handle, 150);
    cancel(cx, handle, "op1-job-13");
    assert!(confirm_open(cx, handle));
    key(cx, handle, "escape");
    line(cx, handle, WRITING);
    assert!(drawn(cx, handle));
    cancel(cx, handle, "op1-job-13");
    let opened = confirm_open(cx, handle);
    if opened {
        key(cx, handle, "escape");
    }
    assert!(job_request().is_none());
    cancel(cx, handle, "op1-job-15");
    assert!(confirm_open(cx, handle));
    key(cx, handle, "tab enter");
    assert_eq!(
        job_request().as_deref(),
        Some(jobs::request("cancel", 15).as_str())
    );
    assert!(job_request().is_none());
    assert!(!opened, "a retry in final flush must refuse Cancel");
}

thread_local! {
    static ELIGIBILITY_PROBES: Cell<usize> = const { Cell::new(0) };
}

pub(in crate::g2::file_ops) fn count_eligibility_probe() {
    ELIGIBILITY_PROBES.set(ELIGIBILITY_PROBES.get() + 1);
}

#[gpui::test]
fn jobs_r3_unchanged_expanded_redraw_has_linear_eligibility_work(cx: &mut TestAppContext) {
    let mut counts = Vec::new();
    for count in [100, 200] {
        let (backend, _) = Backend::test_operation_channel();
        let handle = open_with(cx, backend);
        start(cx, handle);
        for id in 14..13 + count {
            line(
                cx,
                handle,
                &format!(r#"{{"t":"transferstarted","id":{id},"n":1,"moving":false}}"#),
            );
            line(
                cx,
                handle,
                &format!(
                    r#"{{"t":"job","job":{{"id":{id},"kind":"copy","head":"Waiting to copy","state":"waiting","total":1}}}}"#
                ),
            );
        }
        advance(cx, handle, 150);
        assert!(drawn(cx, handle));
        let built = |cx: &mut TestAppContext| {
            handle
                .update(cx, |root, _, cx| {
                    let overlay = root.shell.read(cx).overlay.as_ref().unwrap().read(cx);
                    assert_eq!(overlay.model.wire.queued.len(), count - 1);
                    assert_eq!(overlay.model.blocks.len(), count);
                    overlay.model.blocks_built
                })
                .unwrap()
        };
        let before = built(cx);
        cx.update_window(handle.into(), |_, window, cx| {
            ELIGIBILITY_PROBES.set(0);
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let comparisons = ELIGIBILITY_PROBES.get();
        assert_eq!(built(cx), before, "the redraw must reuse every Jobs block");
        eprintln!("{count} Jobs blocks: {comparisons} eligibility ID probes");
        counts.push(comparisons);
    }
    assert_eq!(counts, [100, 200], "one indexed lookup per Jobs block");
}
