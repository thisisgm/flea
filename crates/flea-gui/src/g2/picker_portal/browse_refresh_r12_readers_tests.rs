//! The picker reads raw indices and resolves rank once across a sparse refresh.
use super::*;
use crate::g2::picker_portal::refresh::RESOLUTIONS;
use flea::{
    ipc::wire::Request,
    jsondoc::{self, Json},
};

fn ipc_value(f: &mut Fixture, function: &str, args: &[&str]) -> String {
    f.read(|picker| {
        picker
            .ipc(
                Request::Call {
                    target: "fleapicker".into(),
                    function: function.into(),
                    arguments: args.iter().map(|arg| (*arg).into()).collect(),
                },
                None,
            )
            .reply
            .stdout
            .trim_end()
            .to_owned()
    })
}

fn sparse_focus(cx: &mut TestAppContext) -> Fixture {
    let (mut f, _) = sparse(cx, false, &[400, 999], false);
    f.update(|picker, cx| picker.move_cursor(999, cx));
    f
}

#[gpui::test]
fn r12_row_at_uses_raw_indices(cx: &mut TestAppContext) {
    let mut f = sparse_focus(cx);
    assert_eq!(ipc_value(&mut f, "rowAt", &["400"]), "400-hit.txt");
    assert_eq!(ipc_value(&mut f, "rowAt", &["999"]), "999-hit.txt");
    assert!(ipc_value(&mut f, "rowAt", &["401"]).is_empty());
}

#[gpui::test]
fn r12_cursor_name_uses_raw_index(cx: &mut TestAppContext) {
    let mut f = sparse_focus(cx);
    assert_eq!(ipc_value(&mut f, "cursorName", &[]), "999-hit.txt");
}

fn agent_read(f: &mut Fixture, method: &str, params: Option<Json>) -> Json {
    let (answer, replies) = std::sync::mpsc::sync_channel(1);
    f.picker.update_in(&mut f.cx, |picker, window, cx| {
        picker.agent_call(
            crate::ipc::server::AgentRequest {
                client_id: 1,
                method: method.into(),
                params,
                answer,
            },
            window,
            cx,
        )
    });
    replies.try_recv().unwrap().unwrap()
}

fn assert_agent_row(row: &Json, index: usize, cursor: bool) {
    assert_eq!(
        row.get("idx").and_then(Json::as_f64),
        Some(index as f64),
        "raw agent row index"
    );
    assert_eq!(row.get("cursor").and_then(Json::as_bool), Some(cursor));
    assert_eq!(
        row.get("name").and_then(Json::as_str),
        Some(format!("{index}-hit.txt").as_str())
    );
}

#[gpui::test]
fn r12_agent_snapshot_uses_raw_indices(cx: &mut TestAppContext) {
    let mut f = sparse_focus(cx);
    let answer = agent_read(&mut f, "agent.snapshot", None);
    let surfaces = answer.get("surfaces").and_then(Json::as_array).unwrap();
    let rows = surfaces[0]
        .get("fields")
        .unwrap()
        .get("viewport")
        .unwrap()
        .get("rows")
        .unwrap()
        .as_array()
        .unwrap();
    assert_agent_row(&rows[0], 400, false);
    assert_agent_row(&rows[1], 999, true);
}

#[gpui::test]
fn r12_agent_query_uses_raw_indices(cx: &mut TestAppContext) {
    let mut f = sparse_focus(cx);
    let answer = agent_read(
        &mut f,
        "agent.query",
        Some(jsondoc::parse(r#"{"text":"999-hit.txt"}"#).unwrap()),
    );
    let rows = answer.get("items").and_then(Json::as_array).unwrap();
    assert_eq!(rows.len(), 1);
    assert_agent_row(&rows[0], 999, true);
}

fn cost(cx: &mut TestAppContext, close: bool) {
    let names: Vec<_> = (0..4200).map(|i| format!("file-{i:04}.txt")).collect();
    let mut matches: Vec<_> = (0..2048).chain([2400, 2800, 3200, 3600, 4000]).collect();
    if close {
        matches[..2046].reverse();
    }
    let mut f = open_folder(cx, &names, false);
    reply_rows(&mut f, 2000, &names[2000..2100], 1);
    f.update(|picker, cx| picker.move_cursor(2046, cx));
    changed(&mut f);
    begin(&mut f, "file-");
    f.update(|picker, cx| picker.move_cursor(2047, cx));
    draw(&mut f);
    drag_scrollbar(&mut f, true);
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[2047], 2047);
    let before = f.listing.sent().len();
    RESOLUTIONS.with(|count| count.set(0));
    if close {
        let id = asked_filter(&f);
        f.listing.say(Line::Reply(format!(
            r#"{{"t":"filtered","id":{id},"query":"file-","n":4200,"rows":[],"close":{matches:?},"listing":2}}"#
        )));
        f.cx.run_until_parked();
    } else {
        filter_rows(&mut f, "file-", names.len(), &matches, 2);
    }
    assert!(
        drain_windows(&mut f, before, &names, 2) >= 3,
        "fixture exercises sparse chunks"
    );
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), 2047);
    assert_eq!(
        RESOLUTIONS.with(|count| count.get()),
        1,
        "resolve match rank once across chunks"
    );
}

#[gpui::test]
fn r12_exact_chunks_reuse_resolved_rank(cx: &mut TestAppContext) {
    cost(cx, false);
}

#[gpui::test]
fn r12_ranked_chunks_reuse_resolved_rank(cx: &mut TestAppContext) {
    cost(cx, true);
}
