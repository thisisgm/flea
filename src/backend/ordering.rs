use super::dirsize::{sort_walk_known, Known, SortSizes, SORT_BUDGET_MS};
use super::extclass::classify;
use super::listing::Listing;
use super::meta::{stat_all_btime, stats_for, PreStat};
use super::metasort;
use super::mime::Db;
use super::proto::dircount::DirSizeMode;
use super::sort::{parse_sort_by, roworder, sort_listing_mode, sortkeys};
use super::sortkey::SortKey;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(crate) enum StatKind {
    Stats,
    Born,
}

// A sort request parsed once and shared by every open group in one re-sort.
pub(crate) struct Request {
    by: String,
    flags: u8,
}

impl Request {
    const DESC: u8 = 1;
    const FOLDERS: u8 = 2;
    const GROUPS: u8 = 4;
    const HIDDEN_LAST: u8 = 8;
    const FOLDERS_BY_NAME: u8 = 16;
    const FOLDER_ITEMS: u8 = 32;

    fn flag(&self, mask: u8) -> bool {
        self.flags & mask != 0
    }

    pub(crate) fn parse(line: &str) -> Result<Self, &'static str> {
        let value = crate::jsondoc::parse(line).map_err(|_| "invalid ordering request")?;
        let default_by = if value.get("c").and_then(|v| v.as_str()) == Some("sort") {
            ""
        } else {
            "name"
        };
        let bool_field =
            |key: &str, default: bool| value.get(key).and_then(|v| v.as_bool()).unwrap_or(default);
        let mut flags = 0;
        flags |= u8::from(bool_field("desc", false)) * Self::DESC;
        flags |= u8::from(bool_field("foldersFirst", true)) * Self::FOLDERS;
        flags |= u8::from(bool_field("groupByKind", false)) * Self::GROUPS;
        // Absent is today's order, so an older client that never names it keeps it.
        flags |= u8::from(bool_field("hiddenLast", false)) * Self::HIDDEN_LAST;
        flags |= u8::from(bool_field("foldersByName", false)) * Self::FOLDERS_BY_NAME;
        let items = value.get("folderSize").and_then(|v| v.as_str()) == Some("items");
        flags |= u8::from(items) * Self::FOLDER_ITEMS;
        Ok(Self {
            by: value
                .get("by")
                .and_then(|v| v.as_str())
                .unwrap_or(default_by)
                .to_owned(),
            flags,
        })
    }

    // A sort never reads the hidden half of the count, only whether folders carry a recursive size.
    fn dir_mode(&self) -> DirSizeMode {
        if self.flag(Self::FOLDER_ITEMS) {
            DirSizeMode::Items { hidden: false }
        } else {
            DirSizeMode::Size
        }
    }

    fn normalized(&self) -> &str {
        match self.by.as_str() {
            "date" => "mtime",
            "created" => "btime",
            other => other,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        let by = self.normalized();
        if matches!(by, "extension" | "random") {
            return Ok(());
        }
        if !["name", "size", "mtime", "btime", "kind"].contains(&by) {
            return Err("no such sort key; send name, size, mtime, btime or kind");
        }
        Ok(())
    }

    pub(crate) fn stat_kind(&self) -> Option<StatKind> {
        match self.normalized() {
            "size" | "mtime" => Some(StatKind::Stats),
            "btime" => Some(StatKind::Born),
            _ => None,
        }
    }

    fn apply(
        &self,
        l: &mut Listing,
        base: &Path,
        mime: &Db,
        known: &Known,
        prepared: PreStat<'_>,
    ) -> Result<(f64, f64, SortSizes), &'static str> {
        if self.by == "size" && self.flag(Self::FOLDERS_BY_NAME) {
            return Ok(super::tuifolders::sort_with(
                l,
                base,
                self.flag(Self::DESC),
                self.flag(Self::HIDDEN_LAST),
                prepared,
            ));
        }
        ordered_known(
            l,
            base,
            mime,
            SortKey {
                by: &self.by,
                desc: self.flag(Self::DESC),
            },
            (
                self.flag(Self::FOLDERS),
                self.flag(Self::GROUPS),
                self.flag(Self::HIDDEN_LAST),
            ),
            known,
            self.dir_mode(),
            prepared,
        )
    }
}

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
    let request = Request::parse(line)?;
    request.apply(l, base, mime, known, PreStat::None)
}

// One group of an outline listing, with the request already parsed and its figures already read.
pub(crate) fn request_known_prepared(
    l: &mut Listing,
    base: &Path,
    mime: &Db,
    request: &Request,
    known: &Known,
    prepared: PreStat<'_>,
) -> Result<(f64, f64, SortSizes), &'static str> {
    request.apply(l, base, mime, known, prepared)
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
        DirSizeMode::Size,
        PreStat::None,
    )
}

// The default retains the shipped fast path; explicit grouping needs only filename MIME lookup.
#[allow(clippy::too_many_arguments)]
fn ordered_known(
    l: &mut Listing,
    base: &Path,
    mime: &Db,
    key: SortKey<'_>,
    (folders, groups, hidden_last): (bool, bool, bool),
    known: &Known,
    dir_mode: DirSizeMode,
    prepared: PreStat<'_>,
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
        let parsed = parse_sort_by(by)?;
        if matches!(parsed, super::sort::SortBy::Name) {
            return Ok(sort_listing_mode(
                l,
                base,
                parsed,
                desc,
                hidden_last,
                known,
                dir_mode,
            ));
        }
        return Ok(metasort::sort_by_stat_prepared(
            l,
            base,
            parsed,
            desc,
            hidden_last,
            known,
            dir_mode,
            prepared,
        ));
    }
    let (stats, born, mut pass_ms) = if by == "size" || by == "mtime" {
        match prepared {
            PreStat::Stats(stats) => (stats.to_vec(), Vec::new(), 0.0),
            _ => {
                let (stats, pass_ms) = stats_for(base, l);
                (stats, Vec::new(), pass_ms)
            }
        }
    } else if by == "btime" {
        match prepared {
            PreStat::Born(born) => (Vec::new(), born.to_vec(), 0.0),
            _ => {
                let (born, pass_ms) = stat_all_btime(base, l);
                (Vec::new(), born, pass_ms)
            }
        }
    } else {
        (Vec::new(), Vec::new(), 0.0)
    };
    // One shared deadline bounds the whole folder pass, so a size sort costs about one slow row.
    let walked: SortSizes = if by == "size" && dir_mode == DirSizeMode::Size {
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
    let seed: SortSizes = if by == "size" && !walked.is_empty() {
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
