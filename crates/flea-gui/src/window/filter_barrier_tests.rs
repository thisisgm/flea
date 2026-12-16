//! A re-read under a standing filter never draws a frame of the rows the filter hides, in List, Grid and Columns.
use super::*;
use flea::jsondoc::Json;
use std::rc::Rc;

const MATCH: &str = "note-";

fn names(total: usize) -> Vec<String> {
    (0..total)
        .map(|at| {
            if at % 3 == 0 {
                format!("{MATCH}{at}.txt")
            } else {
                format!("zz-{at}.bin")
            }
        })
        .collect()
}

fn matches(names: &[String]) -> Vec<usize> {
    (0..names.len())
        .filter(|&at| names[at].starts_with(MATCH))
        .collect()
}

fn joined(rows: &[usize]) -> String {
    rows.iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// The answer the backend writes for `query`: exact rows, or none exact and the matches as close rows in rank order.
fn answer(
    id: u64,
    query: &str,
    listing: usize,
    total: usize,
    rows: &[usize],
    ranked: bool,
) -> String {
    let (exact, close) = if ranked {
        (
            String::new(),
            joined(&rows.iter().rev().copied().collect::<Vec<_>>()),
        )
    } else {
        (joined(rows), String::new())
    };
    format!(
        r#"{{"t":"filtered","id":{id},"query":"{query}","n":{total},"rows":[{exact}],"close":[{close}],"ms":0.010,"listing":{listing}}}"#
    )
}

/// The file names the active view painted in its last frame.
fn painted(cx: &mut TestAppContext, handle: Handle) -> Vec<String> {
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let rows: Vec<usize> = match shell.view {
            View::List => host
                .list
                .borrow()
                .visible()
                .iter()
                .map(|row| row.index)
                .collect(),
            View::Grid => {
                let grid = host.grid.as_ref().expect("Grid mounted").state.borrow();
                grid.drawn().iter().map(|tile| tile.listing).collect()
            }
            View::Columns => host
                .columns
                .as_ref()
                .expect("Columns mounted")
                .painters
                .get(crate::columns::geometry::Slot::Active)
                .expect("the active track painted")
                .borrow()
                .visible()
                .collect(),
            View::Dual => Vec::new(),
        };
        rows.iter()
            .map(|&row| {
                host.pane
                    .held
                    .row(row)
                    .map_or_else(|| format!("unloaded-{row}"), |row| row.name.clone())
            })
            .collect()
    })
}

/// One frame, and the rule every frame keeps: something is drawn, and nothing the filter hides.
fn hidden_free_frame(cx: &mut TestAppContext, handle: Handle, step: &str) {
    frame(cx, handle);
    let names = painted(cx, handle);
    assert!(!names.is_empty(), "{step}: the frame draws the matches");
    let hidden: Vec<&String> = names
        .iter()
        .filter(|name| !name.starts_with(MATCH))
        .collect();
    assert!(
        hidden.is_empty(),
        "{step}: the frame drew hidden rows {hidden:?}"
    );
}

fn rows_line(listing: usize, names: &[String]) -> String {
    let rows = names
        .iter()
        .map(|name| format!(r#"{{"n":"{name}","d":false,"s":1,"m":0,"p":33188,"i":"text-plain"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{rows}]}}"#)
}

fn command(line: &str) -> Option<String> {
    flea::jsondoc::parse(line)
        .ok()?
        .get("c")
        .and_then(Json::as_str)
        .map(str::to_owned)
}

/// What renumbers the folder under the standing filter.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    /// A file moved away on disk and the folder is read again (B01).
    Reread,
    /// The next sort order lands as an unheld pair (B58).
    Sort,
}

fn reread_under_filter(cx: &mut TestAppContext, view: View, query: &str, ranked: bool) {
    renumbered_under_filter(cx, view, query, ranked, Change::Reread);
}

fn sorted_under_filter(cx: &mut TestAppContext, view: View, query: &str, ranked: bool) {
    renumbered_under_filter(cx, view, query, ranked, Change::Sort);
}

fn renumbered_under_filter(
    cx: &mut TestAppContext,
    view: View,
    query: &str,
    ranked: bool,
    change: Change,
) {
    let (handle, mut read) = open(cx);
    let before = names(12);
    edit(cx, handle, |shell, window, cx| {
        shell.set_view(view, window, cx);
        shell.panes[0].as_mut().unwrap().pane.held = Rc::new(crate::pane::Held {
            listing: 2,
            total: before.len(),
            start: 0,
            rows: before
                .iter()
                .map(|name| flea::protocol::RowFacts {
                    name: name.clone(),
                    ..Default::default()
                })
                .collect(),
        });
    });
    frame(cx, handle);
    if view == View::Columns {
        // Every drawn column answers its peek, which ends the entry hold so the active track paints.
        edit(cx, handle, crate::window::columns_tests::host::settle);
        frame(cx, handle);
    }
    while read().is_some() {}
    press(cx, handle, "/", Some("/"), false);
    for key in query.chars() {
        let key = key.to_string();
        press(cx, handle, &key, Some(&key), false);
    }
    let asked: Vec<String> = std::iter::from_fn(&mut read).collect();
    let id = asked.len() as u64;
    assert!(id > 0, "the typed query asked: {asked:?}");
    reply(
        cx,
        handle,
        &answer(id, query, 2, before.len(), &matches(&before), ranked),
    );
    press(cx, handle, "enter", None, false);
    hidden_free_frame(cx, handle, "the standing filter");
    let after: Vec<String> = if change == Change::Reread {
        // A file moved away on disk: the folder is read again and the next numbering arrives.
        edit(cx, handle, |shell, window, cx| {
            shell.transfer_refresh(0, window, cx)
        });
        let sent: Vec<String> = std::iter::from_fn(&mut read).collect();
        assert!(
            sent.iter()
                .any(|line| command(line).as_deref() == Some("list")),
            "the re-read lists the folder: {sent:?}"
        );
        before
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != 1)
            .map(|(_, name)| name.clone())
            .collect()
    } else {
        edit(cx, handle, |shell, window, cx| {
            let step = crate::window::navigate::Step::SortNext;
            assert_eq!(shell.step(0, step, window, cx), Ok(true));
            assert!(!shell.panes[0]
                .as_ref()
                .unwrap()
                .pane
                .swap
                .sorts_out
                .is_empty());
        });
        while read().is_some() {}
        before.iter().rev().cloned().collect()
    };
    hidden_free_frame(cx, handle, "the new numbering in flight");
    reply(
        cx,
        handle,
        &format!(r#"{{"t":"listed","path":"/files","n":{}}}"#, after.len()),
    );
    hidden_free_frame(cx, handle, "the listed line");
    reply(cx, handle, &rows_line(3, &after));
    hidden_free_frame(cx, handle, "the new numbering's rows");
    let filters: Vec<(u64, String)> = std::iter::from_fn(&mut read)
        .filter(|line| command(line).as_deref() == Some("filter"))
        .map(|line| {
            let document = flea::jsondoc::parse(&line).unwrap();
            let id = document.get("id").and_then(Json::as_f64).unwrap() as u64;
            let query = document
                .get("query")
                .and_then(Json::as_str)
                .unwrap()
                .to_owned();
            (id, query)
        })
        .collect();
    let (id, asked) = filters
        .last()
        .cloned()
        .expect("the standing query is asked again");
    assert_eq!(asked, query);
    reply(
        cx,
        handle,
        &answer(id, query, 3, after.len(), &matches(&after), ranked),
    );
    hidden_free_frame(cx, handle, "the new numbering's filter answer");
    edit(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.held.listing, 3, "the new numbering committed");
        assert!(!host.pane.busy());
        let mut shown = host
            .filter
            .shown
            .as_deref()
            .expect("the filter stands")
            .to_vec();
        shown.sort_unstable();
        assert_eq!(shown, matches(&after));
        assert!(host.filter.owner.drawn(3).is_some());
    });
}

#[test]
fn fx_filterframe_list_exact_reread_draws_no_hidden_row() {
    reread_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::List,
        "note",
        false,
    );
}

#[test]
fn fx_filterframe_list_ranked_reread_draws_no_hidden_row() {
    reread_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::List,
        "ntoe",
        true,
    );
}

#[test]
fn fx_filterframe_grid_exact_reread_draws_no_hidden_row() {
    reread_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Grid,
        "note",
        false,
    );
}

#[test]
fn fx_filterframe_grid_ranked_reread_draws_no_hidden_row() {
    reread_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Grid,
        "ntoe",
        true,
    );
}

#[test]
fn fx_filterframe_columns_exact_reread_draws_no_hidden_row() {
    reread_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Columns,
        "note",
        false,
    );
}

#[test]
fn fx_filterframe_columns_ranked_reread_draws_no_hidden_row() {
    reread_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Columns,
        "ntoe",
        true,
    );
}

#[test]
fn fx_filterframe_b58_list_exact_sort_draws_no_hidden_row() {
    sorted_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::List,
        "note",
        false,
    );
}

#[test]
fn fx_filterframe_b58_list_ranked_sort_draws_no_hidden_row() {
    sorted_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::List,
        "ntoe",
        true,
    );
}

#[test]
fn fx_filterframe_b58_grid_exact_sort_draws_no_hidden_row() {
    sorted_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Grid,
        "note",
        false,
    );
}

#[test]
fn fx_filterframe_b58_grid_ranked_sort_draws_no_hidden_row() {
    sorted_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Grid,
        "ntoe",
        true,
    );
}

#[test]
fn fx_filterframe_b58_columns_exact_sort_draws_no_hidden_row() {
    sorted_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Columns,
        "note",
        false,
    );
}

#[test]
fn fx_filterframe_b58_columns_ranked_sort_draws_no_hidden_row() {
    sorted_under_filter(
        &mut crate::window::columns_tests::host::context(),
        View::Columns,
        "ntoe",
        true,
    );
}
