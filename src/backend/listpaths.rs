use super::listwork::{Gate, Rows};
use super::meta::{reach, Meta};
use crate::backend::fsinfo::dev_of;
use crate::backend::listing::Listing;
use crate::backend::proto::listed_line;
use crate::backend::run::forget_rows;
use crate::backend::searchreq::finish_search;
use crate::backend::state::{Held, State, Tables};
use crate::backend::thumbs::Pool;
use flea::bytename::ExactText as _;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

// A listing built from paths the client names instead of a directory it scans; see docs/protocol.md
// "listpaths". The base is always "/", so every entry is its absolute path with the leading slash
// removed and base.join(name) reaches the same file again in phase 2.
pub const BASE: &str = "/";

#[derive(Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Unanswered,
    Gone,
    Entry(bool, bool),
}

fn kind(path: &Path) -> Kind {
    match super::statx::entry_result(path) {
        Ok(meta) => Kind::Entry(meta.is_dir(), meta.is_symlink()),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Kind::Gone,
        Err(_) => Kind::Unanswered,
    }
}

// Keep the client's order across parallel server reads. A timeout says nothing about existence.
pub fn listing_of(paths: &[String]) -> (Listing, f64) {
    let t = Instant::now();
    let mut l = Listing::new();
    l.named_paths = true;
    let table = super::iomount::mount_table().ok();
    let mut rows = Vec::new();
    let mut jobs = Vec::new();
    let mut remote = Vec::new();
    for path in paths {
        // This history can be written by any desktop application.
        let Some(name) = path.strip_prefix('/').filter(|name| !name.is_empty()) else {
            continue;
        };
        let exact = flea::bytename::exact(path);
        if exact.as_os_str().as_encoded_bytes().contains(&0) {
            continue;
        }
        if let Some(table) = &table
            && let (mount, true) = table.classify_io_nofollow(&exact)
        {
            remote.push(rows.len());
            jobs.push((mount.into_owned(), exact, Kind::Unanswered));
            rows.push((name, Kind::Unanswered));
        } else {
            rows.push((name, kind(&exact)));
        }
    }
    if !jobs.is_empty() {
        // BASE joins absolute names here. A recovery notice would reload the root folder.
        let answers = reach::read(Path::new(BASE), None, false, jobs,
            |_, path, _| kind(path), PathBuf::clone);
        for (at, answer) in remote.into_iter().zip(answers) {
            rows[at].1 = answer.unwrap_or_default();
        }
    }
    for (name, kind) in rows {
        match kind {
            Kind::Gone => continue,
            Kind::Entry(dir, link) => l.push_entry(name, dir, link),
            Kind::Unanswered => l.push_entry(name, false, false),
        };
    }
    (l, t.elapsed().as_secs_f64() * 1000.0)
}

pub struct Recent {
    listing: Listing,
    read_ms: f64,
    window: (Vec<Meta>, f64),
    first: usize,
    picker: Option<usize>,
}

fn prepare(paths: &[String], first: usize, line: &str, mime: &super::mime::Db) -> Recent {
    let (mut listing, read_ms) = listing_of(paths);
    super::picker::filter_listing(&mut listing, mime, line);
    let window = super::meta::stat_range(Path::new(BASE), &listing, 0, first);
    Recent { listing, read_ms, window, first, picker: crate::json::field_usize(line, "pickerGen") }
}

pub(super) fn start(
    out: &mut impl Write,
    st: &mut State,
    (pool, tb): (&Pool, &Tables),
    gate: &mut Gate,
    paths: Vec<String>,
    first: usize,
    line: &str,
) {
    if !super::iomount::mount_table().is_ok_and(|table| reach::has_blocking_mount(&table)) {
        return answer(out, st, pool, tb, &paths, first, line);
    }
    let picker = crate::json::field_usize(line, "pickerGen");
    if finish_search(&mut super::listwork::requestgen::Writer::new(out, picker), st, true) {
        forget_rows(st, pool);
    }
    let (line, mime) = (line.to_owned(), Arc::clone(&tb.mime));
    // This permit bounds whole history builds. Row readers enforce each server's own cap.
    gate.read("listpaths", BASE.into(), BASE.into(), picker, move |_permit| {
        Rows::Paths(Box::new(prepare(&paths, first, &line, &mime)))
    });
}

// The wire side, the way searchreq answers a search: one listing built, announced and windowed.
pub fn answer(
    out: &mut impl Write,
    st: &mut State,
    pool: &Pool,
    tb: &Tables,
    paths: &[String],
    first: usize,
    line: &str,
) {
    let picker = crate::json::field_usize(line, "pickerGen");
    finish_search(&mut super::listwork::requestgen::Writer::new(out, picker), st, true);
    land(out, st, pool, tb, prepare(paths, first, line, &tb.mime));
}

pub(super) fn land(out: &mut impl Write, st: &mut State, pool: &Pool, tb: &Tables, recent: Recent) {
    let Recent { listing: l, read_ms, window, first, picker } = recent;
    let out = &mut super::listwork::requestgen::Writer::new(out, picker);
    // A history is small, so a re-read over one always names its added plus removed rows.
    let recheck = st.held == Held::ListPaths;
    let changed = if recheck {
        super::listing::changed_count(&st.listing, &l)
    } else {
        0
    };
    // base and listing only move together, exactly as a list moves them.
    st.base = PathBuf::from(BASE);
    st.listing = l;
    // The held listing is a listpaths one now, so a re-read over it names its count.
    st.held = Held::ListPaths;
    forget_rows(st, pool);
    // The sort figure is always zero: nothing here is sorted, see docs/protocol.md "listpaths".
    let listed = listed_line(
        st.listing.len(),
        read_ms,
        0.0,
        dev_of(&st.base),
        &st.base.exact_text(),
        crate::backend::ops::dir_writable(&st.base),
    );
    let listed = if recheck {
        super::proto::with_changed(&listed, changed)
    } else {
        listed
    };
    writeln!(out, "{}", listed).ok();
    // Rides along unasked, the same first-paint saving a list makes.
    super::windowreq::put_window(out, st, 0, first, tb, None, Ok(window));
    out.flush().ok();
}

#[cfg(test)]
#[path = "listpaths_tests.rs"]
mod tests;
