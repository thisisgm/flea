//! The sort request: the held listing in a new order, read off the loop only when its mount can hang.
use super::*;
use crate::backend::dirsize::{Known, SortSizes};
use crate::backend::iomount;
use crate::backend::mime::Db;

struct Sorted {
    pass_ms: f64,
    sort_ms: f64,
    sized: SortSizes,
    dev: u64,
    writable: bool,
}

// Orders the listing in place and gives it back either way, so a refused key leaves the rows as they were.
fn order(
    mut listing: Listing,
    base: &Path,
    mime: &Db,
    line: &str,
    known: &Known,
) -> (Listing, Result<Sorted, &'static str>) {
    let sorted = crate::backend::ordering::request_known(&mut listing, base, mime, line, known)
        .map(|(pass_ms, sort_ms, sized)| Sorted {
            pass_ms,
            sort_ms,
            sized,
            dev: crate::backend::fsinfo::dev_of(base),
            writable: crate::backend::ops::dir_writable(base),
        });
    (listing, sorted)
}

pub(super) fn answer(
    by: &str,
    anchor: Option<&str>,
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
) {
    st.outline.sort(line);
    close_search_session(st);
    // The walk owns the listing sort would reorder, so it ends first rather than racing it.
    if finish_search(out, st, true) {
        forget_rows(st, pool);
    }
    let body = iomount::mountinfo().unwrap_or_default();
    let remote = iomount::is_remote(&st.base, &body);
    let known = if by == "size"
        && st.held == Held::List
        && !crate::json::field_bool(line, "foldersByName")
        && !remote
    {
        st.sort_sizes(crate::json::field_bool(line, "settle"))
    } else {
        Default::default()
    };
    let first = crate::json::field_usize(line, "first").filter(|&first| first > 0);
    // A share's worker can outlive its deadline, so it works on a copy and the loop keeps the rows it holds.
    let (listing, sorted) = if remote {
        let (base, mime) = (st.base.clone(), Arc::clone(&tb.mime));
        let (copy, request) = (st.listing.clone(), line.to_string());
        match iomount::call_bulk(&st.base, &body, "sort", move || {
            order(copy, &base, &mime, &request, &known)
        }) {
            Ok(done) => done,
            Err(error) => return say(out, &error_line(&error)),
        }
    } else {
        let held = std::mem::replace(&mut st.listing, Listing::with_reserve(0, 0));
        order(held, &st.base, &tb.mime, line, &known)
    };
    // A key that names no order is refused by name, so a client's sort mark can only describe the order it got.
    let sorted = match sorted {
        Ok(sorted) => sorted,
        Err(msg) => {
            if !remote {
                st.listing = listing;
            }
            let error = FleaError {
                where_: "sort".to_string(),
                path: by.to_string(),
                msg: msg.to_string(),
            };
            return say(out, &error_line(&error));
        }
    };
    st.listing = listing;
    forget_rows(st, pool);
    // After forget_rows, which clears the very map this seeds.
    seed_answered(st, &sorted.sized);
    let listed = listed_line(
        st.listing.len(),
        sorted.pass_ms,
        sorted.sort_ms,
        sorted.dev,
        &flea::bytename::path_text(&st.base),
        sorted.writable,
    );
    let listed = crate::backend::outline::with_open(listed, &st.listing);
    let listed = match anchor {
        // The listing is a snapshot, so only a path it never held answers -1.
        Some(anchor) => {
            let at = st
                .listing
                .index_of(&st.base, &flea::bytename::view(anchor))
                .map_or(-1, |index| index as isize);
            with_anchor(&listed, anchor, at)
        }
        None => listed,
    };
    writeln!(out, "{listed}").ok();
    if let Some(first) = first {
        let start = st.listing.first_start(&st.base, anchor, first);
        write_window(out, st, start, first, tb);
    }
    out.flush().ok();
    listing::trim_after(st.listing.len());
}
