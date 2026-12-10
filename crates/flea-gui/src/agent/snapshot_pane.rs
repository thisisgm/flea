//! Pane surface collector: strictly reads `host.pane.held` (Rule 1).
use super::{capabilities, redact::sanitize_text, snapshot::MAX_ROW_LIMIT, SurfaceState};
use crate::{
    state::Shell,
    visual::{number, object},
    window::{pane::PaneHost, startup::View},
};
use flea::jsondoc::Json;

pub(super) fn collect_pane(shell: &Shell, side: usize, row_limit: usize) -> SurfaceState {
    let id = if side == 0 { "pane.0" } else { "pane.1" };
    let mounted = side == 0 || shell.view == View::Dual;
    let Some(host) = mounted.then(|| shell.panes[side].as_ref()).flatten() else {
        return SurfaceState::closed(id, capabilities::PANE_ACTIONS);
    };
    SurfaceState {
        id,
        open: true,
        modal: false,
        agent_forbidden: false,
        fields: pane_fields(host, row_limit),
        actions: capabilities::PANE_ACTIONS,
    }
}

/// Strictly reads only `host.pane.held` (Rule 1: zero backend requests, zero off-viewport stats).
fn pane_fields(host: &PaneHost, row_limit: usize) -> Json {
    let held = &host.pane.held;
    let cap = row_limit.min(MAX_ROW_LIMIT);
    let (slice_start, slice_end) =
        cursor_window_bounds(held.rows.len(), held.start, host.pane.cursor, cap);
    let rows: Vec<Json> = held.rows[slice_start..slice_end]
        .iter()
        .enumerate()
        .map(|(offset, row)| {
            let idx = held.index_at(slice_start + offset);
            let selected = host.selected.binary_search(&idx).is_ok();
            let mut fields = vec![
                ("idx".into(), number(idx)),
                ("name".into(), Json::Str(sanitize_text(&row.name))),
                ("dir".into(), Json::Bool(row.dir)),
                ("size".into(), number(row.size)),
                ("mtime".into(), number(row.mtime)),
                ("selected".into(), Json::Bool(selected)),
                ("cursor".into(), Json::Bool(idx == host.pane.cursor)),
            ];
            if let Some(tags) = row.tags.as_ref().filter(|tags| !tags.is_empty()) {
                fields.push((
                    "tags".into(),
                    Json::Arr(
                        tags.iter()
                            .map(|tag| Json::Str(sanitize_text(tag)))
                            .collect(),
                    ),
                ));
            }
            Json::Obj(fields)
        })
        .collect();
    let selected_indices: Vec<Json> = host
        .selected
        .iter()
        .take(MAX_ROW_LIMIT)
        .map(|&idx| number(idx))
        .collect();
    let folders = host.nav.folders.borrow();
    let sort = object([
        ("by", Json::Str(folders.global.key.into())),
        ("desc", Json::Bool(folders.global.desc)),
        ("folders_first", Json::Bool(folders.folders_first)),
        ("group_by_kind", Json::Bool(folders.group_by_kind)),
        ("hidden_last", Json::Bool(folders.hidden_last)),
    ]);
    object([
        ("path", Json::Str(sanitize_text(&host.path))),
        ("listing_id", number(held.listing)),
        ("total", number(held.total)),
        ("cursor", number(host.pane.cursor)),
        ("selected_indices", Json::Arr(selected_indices)),
        ("selected_total", number(host.selected.len())),
        ("sort", sort),
        ("show_hidden", Json::Bool(folders.hidden)),
        (
            "filter_query",
            Json::Str(sanitize_text(host.filter.owner.query())),
        ),
        ("search_active", Json::Bool(host.search.owner.active())),
        ("state_kind", Json::Str(host.pane.state.kind.name().into())),
        ("busy", Json::Bool(host.pane.busy())),
        (
            "viewport",
            object([
                ("start", number(held.start)),
                ("held_count", number(held.rows.len())),
                ("count", number(rows.len())),
                ("rows", Json::Arr(rows)),
            ]),
        ),
    ])
}

/// Computes a cursor-centered slice `[start, end)` within `held_len`, bounded by `cap`.
pub(crate) fn cursor_window_bounds(
    held_len: usize,
    held_start: usize,
    cursor: usize,
    cap: usize,
) -> (usize, usize) {
    if held_len <= cap {
        return (0, held_len);
    }
    if cap == 0 {
        return (0, 0);
    }
    let rel = cursor.saturating_sub(held_start).min(held_len - 1);
    let half = cap / 2;
    let start = rel.saturating_sub(half).min(held_len - cap);
    (start, start + cap)
}
