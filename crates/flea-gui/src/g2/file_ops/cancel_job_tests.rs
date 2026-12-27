//! Cancel on an unfinished job asks first: Keep running is focused, only Stop reaches the backend.
use super::{
    model::{CancelJobButton, Dialog, Operations},
    press::Press,
    tests::catalog,
};
use crate::window::root::Root;
use flea::ui_logic_file_ops::jobs;
use gpui::{AppContext, Modifiers, TestAppContext, VisualTestContext, WindowHandle};

/// Presses Cancel in the drawn job block, which only opens the question.
pub(crate) fn ask(cx: &mut TestAppContext, handle: WindowHandle<Root>, job: &'static str) {
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let block = visual.debug_bounds(job).expect("the job block is drawn");
    let cancel = gpui::point(block.right() - gpui::px(5.), block.bottom() - gpui::px(10.));
    visual.simulate_click(cancel, Modifiers::none());
    visual.run_until_parked();
}

/// Presses Stop in the open question.
pub(crate) fn stop(cx: &mut TestAppContext, handle: WindowHandle<Root>) {
    cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let button = visual
        .debug_bounds("op1-button-1")
        .expect("the question draws Stop")
        .center();
    visual.simulate_click(button, Modifiers::none());
    visual.run_until_parked();
}

fn line(ops: &mut Operations, text: &str) {
    ops.line(&catalog(), text, 0);
}

fn job(ops: &mut Operations, id: u64, state: &str) {
    line(
        ops,
        &format!(
            r#"{{"t":"job","job":{{"id":{id},"kind":"copy","head":"Copying a.bin","state":"{state}"}}}}"#
        ),
    );
}

fn asked(ops: &Operations) -> Option<(u64, CancelJobButton)> {
    match ops.dialog {
        Some(Dialog::CancelJob { id, focus, .. }) => Some((id, focus)),
        _ => None,
    }
}

fn press_cancel(ops: &mut Operations, id: u64) {
    ops.press(&catalog(), Press::Job(id, jobs::Action::Cancel));
}

#[test]
fn cancel_asks_with_keep_running_focused_and_enter_keeps_the_job() {
    for key in ["enter", "escape"] {
        let mut ops = Operations::new("default");
        job(&mut ops, 7, "running");
        press_cancel(&mut ops, 7);
        assert_eq!(asked(&ops), Some((7, CancelJobButton::Keep)));
        assert!(ops.key(&catalog(), key, false));
        assert!(asked(&ops).is_none(), "{key} closes the question");
        assert!(ops.outbox.is_empty(), "{key} sends nothing");
    }
}

#[test]
fn only_stop_cancels_and_it_names_the_asked_job() {
    let mut ops = Operations::new("default");
    job(&mut ops, 7, "running");
    job(&mut ops, 8, "waiting");
    press_cancel(&mut ops, 8);
    ops.key(&catalog(), "tab", false);
    assert_eq!(asked(&ops), Some((8, CancelJobButton::Stop)));
    ops.key(&catalog(), "enter", false);
    assert_eq!(ops.outbox, [r#"{"c":"jobs","op":"cancel","id":8}"#]);
    assert!(asked(&ops).is_none());
}

#[test]
fn the_question_closes_once_its_job_ends() {
    let mut ops = Operations::new("default");
    job(&mut ops, 7, "running");
    job(&mut ops, 8, "running");
    press_cancel(&mut ops, 7);
    job(&mut ops, 8, "done");
    assert!(asked(&ops).is_some(), "another job's end leaves it open");
    job(&mut ops, 7, "done");
    assert!(asked(&ops).is_none());
    press_cancel(&mut ops, 7);
    assert!(asked(&ops).is_none(), "a finished job is not asked about");
    assert!(ops.outbox.is_empty());
}

#[test]
fn the_question_closes_when_an_extract_ends_on_its_archive_line() {
    let mut ops = Operations::new("default");
    line(&mut ops, r#"{"t":"extractstarted","id":3}"#);
    job(&mut ops, 3, "running");
    press_cancel(&mut ops, 3);
    assert!(asked(&ops).is_some());
    job(&mut ops, 3, "done");
    assert!(
        asked(&ops).is_some(),
        "the held row still presents the extract"
    );
    assert!(ops.extract_done(&catalog(), 3));
    assert!(asked(&ops).is_none());
}

#[test]
fn a_job_list_without_the_asked_job_closes_the_question() {
    let mut ops = Operations::new("default");
    job(&mut ops, 7, "running");
    press_cancel(&mut ops, 7);
    line(&mut ops, r#"{"t":"jobs","jobs":[]}"#);
    assert!(asked(&ops).is_none());
    assert!(ops.outbox.is_empty());
}
