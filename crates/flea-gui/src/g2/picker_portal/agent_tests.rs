//! Read-surface waits through the chooser's real event loop and GPUI presentation feedback.
use super::super::{
    launch,
    tests::fixture::{fixture, Fixture},
};
use crate::{
    agent::{diff::parse_u64, presentation, request_presentation},
    ipc::server::{AgentRequest, Event},
    visual::{number, object},
};
use async_channel::Sender;
use flea::{ipc::agent_wire::Error, jsondoc::Json};
use gpui::TestAppContext;
use std::sync::mpsc::{self, Receiver, TryRecvError};

const CLIENT: u64 = 1;

fn serve(f: &mut Fixture) -> Sender<Event> {
    let (events, received) = async_channel::unbounded();
    f.picker.update_in(&mut f.cx, |picker, window, cx| {
        let served = launch::serve_ipc(received, picker, window, cx);
        picker.keep(served);
    });
    events
}

fn call(
    events: &Sender<Event>,
    method: &str,
    params: Option<Json>,
) -> Receiver<Result<Json, Error>> {
    let (answer, rx) = mpsc::sync_channel(1);
    events
        .try_send(Event::AgentCall(AgentRequest {
            client_id: CLIENT,
            method: method.into(),
            params,
            answer,
        }))
        .expect("send chooser RPC");
    rx
}

fn reply(rx: Receiver<Result<Json, Error>>) -> Json {
    rx.try_recv()
        .expect("chooser RPC replied")
        .expect("success")
}

fn frame(json: &Json) -> u64 {
    json.get("presented_frame")
        .and_then(parse_u64)
        .expect("frame count")
}

fn present(f: &mut Fixture) {
    f.cx.platform_window()
        .simulate_frame_request(request_presentation());
    let terminal = f.cx.update(|window, _| presentation(window));
    f.cx.platform_window().simulate_frame_terminal(terminal);
    f.cx.run_until_parked();
}

#[gpui::test]
fn picker_frame_wait_wakes_on_presentation(cx: &mut TestAppContext) {
    let mut f = fixture(cx, "{}", None);
    f.cx.platform_window().enable_frame_feedback();
    let events = serve(&mut f);
    present(&mut f);

    let hello = call(&events, "agent.hello", None);
    let snapshot = call(&events, "agent.snapshot", None);
    f.cx.run_until_parked();
    let frame_before = frame(&reply(hello));
    assert!(frame_before > 0);
    assert_eq!(frame(&reply(snapshot)), frame_before);

    let pending = call(
        &events,
        "agent.wait",
        Some(object([("presented_frame_gt", number(frame_before))])),
    );
    f.cx.run_until_parked();
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));
    present(&mut f);
    assert!(frame(&reply(pending)) > frame_before);
    assert!(f.read(|picker| picker.agent.presented_watch.is_none()));
}

#[gpui::test]
fn picker_save_review_keeps_snapshot_busy_and_settled_wait_pending(cx: &mut TestAppContext) {
    const REVIEW_REQUEST: u64 = 1;
    let mut f = fixture(cx, r#"{"mode":"save"}"#, None);
    let events = serve(&mut f);
    f.update(|picker, _| {
        picker.listing.state = "ready";
        assert_eq!(picker.mark_request, 0);
        assert_eq!(picker.save_request, 0);
        picker.review_request = REVIEW_REQUEST;
    });
    let snapshot = call(&events, "agent.snapshot", None);
    let pending = call(
        &events,
        "agent.wait",
        Some(object([("settled", Json::Bool(true))])),
    );
    f.cx.run_until_parked();
    assert_eq!(
        reply(snapshot).get("idle").and_then(Json::as_bool),
        Some(false)
    );
    assert!(matches!(pending.try_recv(), Err(TryRecvError::Empty)));

    f.update(|picker, cx| {
        picker.review_request = 0;
        cx.notify();
    });
    let snapshot = call(&events, "agent.snapshot", None);
    f.cx.run_until_parked();
    assert_eq!(
        reply(pending).get("settled").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        reply(snapshot).get("idle").and_then(Json::as_bool),
        Some(true)
    );
}
