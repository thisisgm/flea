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
    let dev = if listing.base_dev != 0 {
        listing.base_dev
    } else {
        crate::backend::fsinfo::dev_of(base)
    };
    let writable = listing
        .base_writable
        .unwrap_or_else(|| crate::backend::ops::dir_writable(base));
    let sorted = crate::backend::ordering::request_known(&mut listing, base, mime, line, known)
        .map(|(pass_ms, sort_ms, sized)| Sorted {
            pass_ms,
            sort_ms,
            sized,
            dev,
            writable,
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

#[cfg(test)]
mod gvfs_cached_tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    #[test]
    fn gvfs_list_and_sort_keep_device_and_writable_without_reprobing() {
        struct Guard {
            ro: std::path::PathBuf,
        }
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.ro, std::fs::Permissions::from_mode(0o755));
                crate::backend::gvfsroot::set_test_run_user(None);
                crate::backend::gvfslist::set_test_gio_bin(None);
            }
        }
        let d = TestDir::new("gvfs-keep-dev-writable");
        let rw = d.dir("1000/gvfs/sftp:host=srv,user=gm/rw");
        let ro = d.dir("1000/gvfs/sftp:host=srv,user=gm/ro");
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        let gio = d.script(
            "gio",
            "#!/bin/sh\nprintf '%s\\n' 'sftp://srv/a.txt\t3\t(regular)\ttime::modified=100' 'sftp://srv/b.txt\t9\t(regular)\ttime::modified=200'\n",
        );
        crate::backend::gvfsroot::set_test_run_user(Some(d.path()));
        crate::backend::gvfslist::set_test_gio_bin(Some(gio.to_string_lossy().into_owned()));
        let _guard = Guard { ro: ro.clone() };
        let mime = Arc::new(Db::load());
        let (tx, _rx) = crate::backend::events::channel();
        let known = Known::new();

        for (dir, expect_writable) in [(&rw, true), (&ro, false)] {
            let expected_dev = std::fs::metadata(dir).unwrap().dev();
            let mut listed = crate::backend::iomount::scan_dir(
                dir.to_string_lossy().into_owned(),
                false,
                10,
                r#"{"c":"list","by":"name"}"#.into(),
                Arc::clone(&mime),
                -1,
                tx.clone(),
            )
            .expect("gvfs scan succeeds");
            assert_eq!(listed.dev, expected_dev);
            assert_eq!(listed.writable, expect_writable);
            // Facts the disk does not hold: a sort that asks the folder again would lose them.
            listed.listing.base_dev = expected_dev + 1;
            listed.listing.base_writable = Some(!expect_writable);
            let (_listing, sorted) = order(
                listed.listing,
                dir,
                &mime,
                r#"{"c":"sort","by":"mtime","desc":true}"#,
                &known,
            );
            let sorted = sorted.expect("sort succeeds");
            assert_eq!(sorted.dev, expected_dev + 1, "sort must reuse the listing's device");
            assert_eq!(sorted.writable, !expect_writable, "sort must reuse the listing's answer");
        }
    }
}
