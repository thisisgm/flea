//! Coverage and ranked-cursor work across ordinary row windows.
use super::*;
use crate::g2::{
    picker_listing::refresh_viewport::CURSOR_SCAN_STEPS,
    picker_portal::pointer_tests::{notch, thumb},
};
use flea::{
    ipc::wire::Request,
    jsondoc::{self, Json},
};

fn names(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("file-{i:05}.txt")).collect()
}

fn late_filtered(cx: &mut TestAppContext, grid: bool, clear: &str) {
    let names = names(1000);
    let mut f = open_folder(cx, &names, grid);
    begin(&mut f, "hit");
    let before = f.listing.sent().len();
    filter_rows(&mut f, "hit", names.len(), &[0, 999], 1);
    assert_eq!(requested_window(&f, before), (999, 1));
    keys(&mut f, clear);
    assert!(f.read(|p| p.find.owner.query().is_empty()));
    assert_eq!(assert_drawn_rows(&mut f, &names)[0], 0);
    let before = f.listing.sent().len();
    reply_rows(&mut f, 999, &names[999..], 1);
    assert_eq!(
        assert_drawn_rows(&mut f, &names)[0],
        0,
        "late filtered reply keeps the viewport"
    );
    assert!(
        window_lines(&f, before).is_empty(),
        "covered viewport needs no recovery"
    );
}

#[gpui::test]
fn r13_late_filtered_reply_after_list_escape(cx: &mut TestAppContext) {
    late_filtered(cx, false, "escape");
}

#[gpui::test]
fn r13_late_filtered_reply_after_list_backspace(cx: &mut TestAppContext) {
    late_filtered(cx, false, "backspace backspace backspace");
}

#[gpui::test]
fn r13_late_filtered_reply_after_grid_escape(cx: &mut TestAppContext) {
    late_filtered(cx, true, "escape");
}

#[gpui::test]
fn r13_late_filtered_reply_after_grid_backspace(cx: &mut TestAppContext) {
    late_filtered(cx, true, "backspace backspace backspace");
}

#[gpui::test]
fn r13_zoom_out_refills_after_disjoint_filtered_drag(cx: &mut TestAppContext) {
    let hits: Vec<_> = (0..400).chain([999]).collect();
    let (mut f, names) = sparse(cx, true, &hits, true);
    let before = f.listing.sent().len();
    drag_scrollbar_to_top(&mut f);
    assert!(drain_windows(&mut f, before, &names, 2) > 0);
    let old = assert_drawn_rows(&mut f, &names);
    assert_eq!(old.first(), Some(&0));
    let held = f.update(|p, cx| p.browse.listing.read(cx).listing().held());
    assert!(!held.indexed(), "disjoint drag lands contiguous rows");
    let before = f.listing.sent().len();
    notch(&mut f, -15., true);
    assert_eq!(thumb(&mut f), "small");
    draw(&mut f);
    assert!(drawn_indices(&mut f).len() > old.len());
    assert!(
        drain_windows(&mut f, before, &names, 2) > 0,
        "zoom out must refill newly visible matches"
    );
    assert_drawn_rows(&mut f, &names);
}

fn resize_filtered(cx: &mut TestAppContext, grid: bool, contiguous: bool) {
    let names = names(1000);
    let mut f = open_folder(cx, &names, grid);
    f.cx.simulate_resize(gpui::size(px(390.), px(650.)));
    draw(&mut f);
    changed(&mut f);
    begin(&mut f, "hit");
    draw(&mut f);
    let visible = drawn_indices(&mut f).len();
    let last = if contiguous { visible - 1 } else { 998 };
    let hits: Vec<_> = (0..visible - 1).chain([last, 999]).collect();
    listed_window(&mut f, &names, 2);
    located(&mut f, &names[0], 0);
    let before = f.listing.sent().len();
    filter_rows(&mut f, "hit", names.len(), &hits, 2);
    drain_windows(&mut f, before, &names, 2);
    let old = assert_drawn_rows(&mut f, &names);
    assert!(old.contains(&last) && !old.contains(&999));
    assert_eq!(
        f.update(|p, cx| p.browse.listing.read(cx).listing().held().indexed()),
        !contiguous
    );
    let before = f.listing.sent().len();
    f.cx.simulate_resize(gpui::size(px(390.), px(1200.)));
    draw(&mut f);
    assert!(
        drawn_indices(&mut f).contains(&999),
        "taller viewport exposes the far match"
    );
    assert!(
        drain_windows(&mut f, before, &names, 2) > 0,
        "filtered resize must refill"
    );
    assert_drawn_rows(&mut f, &names);
}

fn resize_plain(cx: &mut TestAppContext, grid: bool) {
    let names = names(1000);
    let mut f = open_folder(cx, &names, grid);
    f.cx.simulate_resize(gpui::size(px(390.), px(650.)));
    draw(&mut f);
    let drawn = drawn_indices(&mut f).len();
    changed(&mut f);
    f.listing.say(Line::Reply(
        r#"{"t":"listed","n":1000,"path":"/d","listing":2}"#.into(),
    ));
    reply_rows(&mut f, 0, &names[..drawn], 2);
    located(&mut f, &names[0], 0);
    assert_eq!(f.read(|p| p.listing.state), "ready");
    assert_drawn_rows(&mut f, &names);
    let before = f.listing.sent().len();
    f.cx.simulate_resize(gpui::size(px(390.), px(1200.)));
    draw(&mut f);
    assert!(drawn_indices(&mut f).len() > drawn);
    assert!(
        drain_windows(&mut f, before, &names, 2) > 0,
        "plain resize must refill"
    );
    assert_drawn_rows(&mut f, &names);
}

#[gpui::test]
fn r13_taller_filtered_list_refills(cx: &mut TestAppContext) {
    resize_filtered(cx, false, false);
}

#[gpui::test]
fn r13_taller_filtered_grid_refills(cx: &mut TestAppContext) {
    resize_filtered(cx, true, false);
}

#[gpui::test]
fn r13_taller_filtered_grid_refills_contiguous_window(cx: &mut TestAppContext) {
    resize_filtered(cx, true, true);
}

#[gpui::test]
fn r13_taller_plain_list_refills(cx: &mut TestAppContext) {
    resize_plain(cx, false);
}

#[gpui::test]
fn r13_taller_plain_grid_refills(cx: &mut TestAppContext) {
    resize_plain(cx, true);
}

fn ranked_steps(cx: &mut TestAppContext, middle: usize) -> usize {
    let names = names(20_100);
    let hits: Vec<_> = (1..=30)
        .map(|i| i * 400)
        .chain(12_001..12_001 + middle)
        .chain(20_000..20_100)
        .chain([0])
        .collect();
    let mut f = open_folder(cx, &names, false);
    f.cx.simulate_resize(gpui::size(px(650.), px(320.)));
    draw(&mut f);
    begin(&mut f, "hit");
    draw(&mut f);
    let bottom = f.update(|p, cx| {
        let view = p.browse.listing.read(cx);
        let drawn = view.drawn();
        hits.len() as f32 * drawn.file_metrics().row - f32::from(drawn.drawn.bounds.size.height)
    });
    set_scroll(&mut f, bottom);
    let before = f.listing.sent().len();
    let id = asked_filter(&f);
    filter(
        &mut f,
        &format!(
            r#"{{"t":"filtered","id":{id},"query":"hit","n":{},"rows":[],"close":{hits:?},"listing":1}}"#,
            names.len()
        ),
    );
    drain_windows(&mut f, before, &names, 1);
    assert_eq!(f.read(|p| p.listing.cursor), 0);
    assert_eq!(assert_drawn_rows(&mut f, &names).last(), Some(&0));
    let before = f.listing.sent().len();
    drag_scrollbar_to_top(&mut f);
    CURSOR_SCAN_STEPS.with(|steps| steps.set(0));
    assert!(
        drain_windows(&mut f, before, &names, 1) >= 3,
        "sparse ranked prefix spans several replies"
    );
    assert_eq!(assert_drawn_rows(&mut f, &names).first(), Some(&400));
    assert_eq!(f.read(|p| p.listing.cursor), 0);
    CURSOR_SCAN_STEPS.with(|steps| steps.get())
}

#[gpui::test]
fn r13_ordinary_windows_do_not_rescan_ranked_cursor(cx: &mut TestAppContext) {
    let short = ranked_steps(cx, 500);
    let long = ranked_steps(cx, 7000);
    assert_eq!(
        (short, long),
        (0, 0),
        "row-only chunks must reuse ranked membership"
    );
}

#[gpui::test]
fn r13_ipc_snapshot_exposes_raw_row_indices(cx: &mut TestAppContext) {
    let (mut f, _) = sparse(cx, false, &[400, 999], false);
    let reply = f.read(|p| {
        p.ipc(
            Request::Call {
                target: "fleapicker".into(),
                function: "snapshot".into(),
                arguments: Vec::new(),
            },
            Some(&p.drawn),
        )
        .reply
    });
    assert_eq!(reply.code, 0);
    let snapshot = jsondoc::parse(&reply.stdout).unwrap();
    let rows = snapshot.get("rows").and_then(Json::as_array).unwrap();
    let indices: Vec<_> = rows
        .iter()
        .map(|row| row.get("index").and_then(Json::as_f64))
        .collect();
    assert_eq!(
        indices,
        [Some(400.), Some(999.)],
        "sparse IPC rows carry their raw indices"
    );
}
