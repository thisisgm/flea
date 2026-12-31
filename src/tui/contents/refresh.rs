//! Keep the viewport and remap row identities in a standing contents listing.
use super::{Mark, Model, Query, Wire};
use crate::{
    jsondoc::Json,
    tui::wire::{count, flag, number, text, word},
};
use flea::{bytename::ExactText as _, ui_logic_file_search::CONTENTS_REMAP_BATCH};
use std::{collections::{BTreeMap, BTreeSet}, io};

#[derive(Default)]
pub(super) struct State {
    pending: Option<Pending>,
    extra_cursor: Option<usize>,
    reveal_after_remap: bool,
}

#[derive(Default)]
struct Mapped {
    rows: BTreeSet<usize>,
    marks: BTreeMap<usize, Mark>,
}

struct Pending {
    from: usize,
    cursor: usize,
    marks: BTreeSet<usize>,
    shown_cursor: usize,
    shown_marks: BTreeSet<usize>,
    needs_cursor: bool,
    needs_marks: bool,
    mapped: Mapped,
}

impl State {
    pub(super) fn restoring(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.needs_cursor || pending.needs_marks)
    }

    pub(super) fn takes_page(&mut self, start: usize) -> bool {
        if self.extra_cursor == Some(start) {
            self.extra_cursor = None;
            true
        } else {
            false
        }
    }
}

pub(in crate::tui) fn remapping(m: &Model) -> bool {
    m.find.refresh.restoring()
}

pub(in crate::tui) fn reveal_after_remap(m: &mut Model) {
    m.find.refresh.reveal_after_remap = true;
}

pub(super) struct Anchors {
    names: BTreeSet<String>,
    cursor_name: Option<String>,
    filtered_top: usize,
    pending: Pending,
    sent: bool,
}

pub(super) fn capture(m: &mut Model) -> Anchors {
    let previous = m.find.refresh.pending.take();
    Anchors {
        names: m
            .selected
            .iter()
            .filter_map(|i| {
                m.rows
                    .get(i)
                    .map(|row| row.name.clone())
                    .or_else(|| m.find.marks.get(i).map(|mark| mark.path.clone()))
            })
            .collect(),
        cursor_name: (!previous
            .as_ref()
            .is_some_and(|pending| pending.needs_cursor))
        .then(|| m.rows.get(&m.cursor).map(|row| row.name.clone()))
        .flatten(),
        filtered_top: m.name_filter.top,
        sent: previous.is_some(),
        pending: previous.unwrap_or_else(|| Pending {
            from: m.find.listing,
            cursor: m.cursor,
            marks: m.selected.clone(),
            shown_cursor: m.cursor,
            shown_marks: BTreeSet::new(),
            needs_cursor: m.total > 0,
            needs_marks: false,
            mapped: Mapped::default(),
        }),
    }
}

pub(super) fn land(m: &mut Model, mut anchors: Anchors, wire: &mut Wire) -> io::Result<()> {
    m.top = m.top.min(m.total.saturating_sub(1));
    m.name_filter.top = anchors.filtered_top;
    let mut cursor_found = false;
    for (&index, row) in &m.rows {
        if anchors.cursor_name.as_ref() == Some(&row.name) {
            m.cursor = index;
            cursor_found = true;
        }
        if anchors.names.contains(&row.name) {
            m.selected.insert(index);
        }
    }
    if !m.selected.is_empty() {
        m.relist.input.mark_bulk_selection(false);
    }
    m.remember_visible_selection();
    let pending = &mut anchors.pending;
    pending.shown_cursor = m.cursor;
    pending.shown_marks = m.selected.clone();
    pending.needs_cursor = m.total > 0 && !cursor_found;
    pending.needs_marks = m.total > 0 && !pending.marks.is_empty();
    pending.mapped = Mapped::default();
    if !anchors.sent {
        wire.send(vec![
            ("c", word("searchremap")),
            (
                "gen",
                number(m.find.active.as_ref().expect("standing contents").r#gen),
            ),
            ("from", number(pending.from)),
            ("cursor", number(pending.cursor)),
            ("markIdentity", Json::Bool(true)),
            (
                "rows",
                Json::Arr(pending.marks.iter().copied().map(number).collect()),
            ),
        ])?;
    }
    m.find.refresh.pending = Some(anchors.pending);
    if m.find.refresh.restoring() {
        return Ok(());
    }
    fill(m, wire)
}

pub(super) fn remapped(m: &mut Model, value: &Json, wire: &mut Wire) -> io::Result<bool> {
    if m.find
        .active
        .as_ref()
        .is_none_or(|active| active.r#gen != count(value, "gen"))
        || m.find
            .refresh
            .pending
            .as_ref()
            .is_none_or(|pending| pending.from != count(value, "from"))
    {
        return Ok(true);
    }
    let pending = m.find.refresh.pending.as_mut().expect("checked remap");
    let more = flag(value, "more");
    if flag(value, "ok") && count(value, "listing") == m.find.listing {
        pending.mapped.extend(value, m.total);
        if !more && pending.shown_cursor == m.cursor {
            m.cursor = value.get("cursor").and_then(|i| row_index(i, m.total)).unwrap_or(m.cursor);
        }
    }
    if more {
        return Ok(true);
    }
    let pending = m.find.refresh.pending.take().expect("checked remap");
    if flag(value, "ok") && count(value, "listing") == m.find.listing
        && pending.shown_marks == m.selected
    {
        m.selected = pending.mapped.rows;
        m.find.marks = pending.mapped.marks;
        m.selected_rows.clear();
        m.relist.input.mark_bulk_selection(m.selected.is_empty());
        m.remember_visible_selection();
    }
    if std::mem::take(&mut m.find.refresh.reveal_after_remap) {
        m.window(wire)?;
    } else if pending.needs_cursor || pending.needs_marks || !m.rows.contains_key(&m.cursor) {
        fill(m, wire)?;
    }
    Ok(true)
}

fn row_index(value: &Json, total: usize) -> Option<usize> {
    match value {
        Json::Num(n) => n.parse::<usize>().ok().filter(|&i| i < total),
        _ => None,
    }
}

impl Mapped {
    fn extend(&mut self, value: &Json, total: usize) {
        let rows = value.get("rows").and_then(Json::as_array).unwrap_or(&[]);
        let marks = value.get("marks").and_then(Json::as_array).unwrap_or(&[]);
        let batch: BTreeSet<_> = rows.iter().filter_map(|i| row_index(i, total)).collect();
        self.rows.extend(batch.iter().copied());
        if rows.len() > CONTENTS_REMAP_BATCH || marks.len() > CONTENTS_REMAP_BATCH {
            return;
        }
        for mark in marks {
            if let Some(index) = mark.get("row").and_then(|i| row_index(i, total))
                && batch.contains(&index)
                && let Some(identity) = Mark::parse(mark)
            {
                self.marks.insert(index, identity);
            }
        }
    }
}

fn fill(m: &mut Model, wire: &mut Wire) -> io::Result<()> {
    if !m.filter.is_empty() {
        return super::super::filter::refresh(m, wire);
    }
    let end = (m.top + m.file_capacity()).min(m.total);
    let top = m.top;
    let extra = fetch_cursor(m, wire, |i| (top..end).contains(&i))?;
    if (m.top..end).any(|i| !m.rows.contains_key(&i)) || extra && end > m.top {
        wire.send(vec![
            ("c", word("window")),
            ("start", number(m.top)),
            ("count", number(end - m.top)),
        ])?;
    }
    Ok(())
}

pub(in crate::tui) fn fetch_cursor(
    m: &mut Model,
    wire: &mut Wire,
    in_view: impl Fn(usize) -> bool,
) -> io::Result<bool> {
    if m.cursor >= m.total || in_view(m.cursor) || m.rows.contains_key(&m.cursor) {
        return Ok(false);
    }
    // Fetch the offscreen cursor before the displayed window takes the backend cache.
    wire.send(vec![("c", word("window")), ("start", number(m.cursor)), ("count", number(1))])?;
    m.find.refresh.extra_cursor = Some(m.cursor);
    Ok(true)
}

pub(super) fn replace(
    m: &mut Model,
    ask: &Query,
    (total, listing): (usize, usize),
    refresh: bool,
    wire: &mut Wire,
) -> io::Result<()> {
    let listed = m.find.block.listed.take().unwrap();
    let enter_after = refresh && m.name_filter.enter_after;
    m.invalidate_rows();
    m.name_filter.enter_after = enter_after;
    m.find.matches.clear();
    m.search_path(ask.root.clone(), wire)?;
    m.total = total;
    m.cursor = if refresh {
        m.cursor.min(total.saturating_sub(1))
    } else {
        m.top = 0;
        m.filter.clear();
        m.sort_anchor
            .as_ref()
            .filter(|p| p.exact_text() == text(&listed, "anchor"))
            .and_then(|_| listed.get("anchorIndex").and_then(Json::as_f64))
            .filter(|index| *index >= 0.0 && *index < total as f64)
            .map_or(0, |index| index as usize)
    };
    if refresh {
        m.find.refresh.extra_cursor = None;
    } else {
        m.find.refresh = State::default();
    }
    m.search_query = ask.query.clone();
    m.find.active = Some(ask.clone());
    m.find.listing = listing;
    wire.listing = Some(listing);
    Ok(())
}
