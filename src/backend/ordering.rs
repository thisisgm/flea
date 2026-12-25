use super::dirsize::{sort_walk_known, Known, SortSizes, SORT_BUDGET_MS};
use super::extclass::classify;
use super::listing::Listing;
use super::meta::{stat_all_btime, stats_for};
use super::metasort;
use super::mime::Db;
use super::sort::{parse_sort_by, roworder, sort_listing, sortkeys};
use super::sortkey::SortKey;
use crate::jsondoc::Json;
use std::path::Path;
use std::time::{Duration, Instant};

// Sample input: {"c":"list","by":"name","desc":false,"foldersFirst":true,"groupByKind":false,"hiddenLast":false}
pub fn request(
    l: &mut Listing,
    base: &Path,
    mime: &Db,
    line: &str,
) -> Result<(f64, f64, SortSizes), &'static str> {
    request_known(l, base, mime, line, &Known::new())
}

pub fn request_known(
    l: &mut Listing,
    base: &Path,
    mime: &Db,
    line: &str,
    known: &Known,
) -> Result<(f64, f64, SortSizes), &'static str> {
    if !l.outline_open.is_empty() {
        return super::outline::ordered(l, base, mime, line, known);
    }
    request_parsed(l, base, mime, &parsed(line)?, known)
}

// Read once for every folder one listing orders by it.
pub(super) fn parsed(line: &str) -> Result<Json, &'static str> {
    crate::jsondoc::parse(line).map_err(|_| "invalid ordering request")
}

pub(super) fn request_parsed(
    l: &mut Listing,
    base: &Path,
    mime: &Db,
    value: &Json,
    known: &Known,
) -> Result<(f64, f64, SortSizes), &'static str> {
    let default_by = if value.get("c").and_then(|v| v.as_str()) == Some("sort") {
        ""
    } else {
        "name"
    };
    let by = value
        .get("by")
        .and_then(|v| v.as_str())
        .unwrap_or(default_by);
    let desc = value.get("desc").and_then(|v| v.as_bool()).unwrap_or(false);
    let folders = value
        .get("foldersFirst")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let groups = value
        .get("groupByKind")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    // Absent is today's order, so an older client that never names it keeps it.
    let hidden_last = value
        .get("hiddenLast")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if by == "size" && value.get("foldersByName").and_then(|v| v.as_bool()) == Some(true) {
        return Ok(super::tuifolders::sort(l, base, desc, hidden_last));
    }
    ordered_known(
        l,
        base,
        mime,
        SortKey { by, desc },
        (folders, groups, hidden_last),
        known,
    )
}

#[cfg(test)]
pub fn ordered(
    l: &mut Listing,
    base: &Path,
    mime: &Db,
    key: SortKey<'_>,
    folders: bool,
    groups: bool,
    hidden_last: bool,
) -> Result<(f64, f64, SortSizes), &'static str> {
    ordered_known(
        l,
        base,
        mime,
        key,
        (folders, groups, hidden_last),
        &Known::new(),
    )
}

// The default retains the shipped fast path; explicit grouping needs only filename MIME lookup.
fn ordered_known(
    l: &mut Listing,
    base: &Path,
    mime: &Db,
    key: SortKey<'_>,
    (folders, groups, hidden_last): (bool, bool, bool),
    known: &Known,
) -> Result<(f64, f64, SortSizes), &'static str> {
    let SortKey { by, desc } = key;
    let by = match by {
        "date" => "mtime",
        "created" => "btime",
        other => other,
    };
    if matches!(by, "extension" | "random") {
        // Both orders read names alone, so no metadata pass is reported.
        let sort = super::paritysort::sort(l, by, desc, folders, hidden_last);
        return Ok((0.0, sort, Vec::new()));
    }
    if !["name", "size", "mtime", "btime", "kind"].contains(&by) {
        return Err("no such sort key; send name, size, mtime, btime or kind");
    }
    if by != "kind" && folders && !groups {
        return Ok(sort_listing(
            l,
            base,
            parse_sort_by(by)?,
            desc,
            hidden_last,
            known,
        ));
    }
    let (stats, born, mut pass_ms) = if by == "size" || by == "mtime" {
        let (stats, pass_ms) = stats_for(base, l);
        (stats, Vec::new(), pass_ms)
    } else if by == "btime" {
        let (born, pass_ms) = stat_all_btime(base, l);
        (Vec::new(), born, pass_ms)
    } else {
        (Vec::new(), Vec::new(), 0.0)
    };
    // One shared deadline bounds the whole folder pass, so a size sort costs about one slow row.
    let walked: SortSizes = if by == "size" {
        let t = Instant::now();
        let walked = sort_walk_known(
            base,
            classify(base),
            l,
            &stats,
            t + Duration::from_millis(SORT_BUDGET_MS),
            known,
        );
        pass_ms += t.elapsed().as_secs_f64() * 1000.0;
        walked
    } else {
        Vec::new()
    };
    let start = Instant::now();
    let kinds = (by == "kind" || groups).then(|| roworder::kinds(l, mime));
    let extensions = (by == "kind").then(|| roworder::extensions(l));
    let image = |row: usize| {
        let kind = kinds.as_ref().and_then(|kinds| kinds.text(row));
        groups && kind.is_some_and(|kind| kind.starts_with("image/"))
    };
    let figure_key = parse_sort_by(by).ok();
    let order = roworder::order(
        l,
        desc,
        // Hidden entries follow every visible one, then folders lead, then images when grouping.
        |row| {
            let leads = l.is_dir(row) && (folders || groups);
            (sortkeys::rank(l.name(row), leads, hidden_last) << 1) | u8::from(!image(row))
        },
        |row| match (figure_key, &kinds) {
            (Some(by), _) => metasort::figure(l, &stats, &born, &walked, by, row),
            (None, Some(kinds)) => kinds.rank(row).into(),
            (None, None) => 0,
        },
        extensions.as_ref(),
    );
    // Final row order, so the caller seeds its answered-row cache instead of walking them again.
    let seed: SortSizes = if by == "size" {
        order.iter().map(|&row| walked[row as usize]).collect()
    } else {
        Vec::new()
    };
    l.spans = order.iter().map(|&row| l.spans[row as usize]).collect();
    Ok((pass_ms, start.elapsed().as_secs_f64() * 1000.0, seed))
}

#[cfg(test)]
#[path = "ordering_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ordering_keyed_tests.rs"]
mod keyed_tests;

#[cfg(test)]
#[path = "ordering_hidden_tests.rs"]
mod hidden_tests;
