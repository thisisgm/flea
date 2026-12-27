//! The sort request: the held listing in a new order, read off the loop when its mount can hang.
use super::*;
use crate::backend::dirsize::{Known, SortSizes};
use crate::backend::iomount;
use crate::backend::mime::Db;
use crate::backend::windowreq;

struct Sorted {
    pass_ms: f64,
    sort_ms: f64,
    sized: SortSizes,
    dev: u64,
    writable: bool,
}

type Ordered = (Listing, Result<Sorted, &'static str>);

// What the answer names from its request, kept with the read while it is out.
struct Named {
    by: String,
    anchor: Option<String>,
    first: Option<usize>,
    own_writes: u64,
}

// A remote folder's order, or the refusal of a mount that never answered.
pub(crate) struct Remote {
    named: Named,
    done: Result<Ordered, FleaError>,
}

// A sorted listing held back until its first window lands so listed + rows are emitted atomically.
pub(crate) struct Pending {
    named: Named,
    listing: Listing,
    sorted: Sorted,
}

impl Pending {
    pub(crate) fn listing(&self) -> &Listing {
        &self.listing
    }
}

// Orders the listing in place and gives it back either way, so a refused key leaves the rows as they were.
fn order(
    mut listing: Listing,
    base: &Path,
    mime: &Db,
    line: &str,
    known: &Known,
    pace: Option<&iomount::Pace>,
) -> Ordered {
    #[cfg(test)]
    crate::backend::scanhold::held_beating(
        &base.to_string_lossy(),
        crate::backend::scanhold::Stage::Rows,
        pace,
    );
    let dev = if listing.base_dev != 0 {
        listing.base_dev
    } else {
        let dev = crate::backend::fsinfo::dev_of(base);
        if let Some(active) = pace {
            active.beat();
        }
        dev
    };
    let writable = listing.base_writable.unwrap_or_else(|| {
        let writable = crate::backend::ops::dir_writable(base);
        if let Some(active) = pace {
            active.beat();
        }
        writable
    });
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

#[allow(clippy::too_many_arguments)]
pub(super) fn answer(
    by: &str,
    anchor: Option<&str>,
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    gate: &mut Gate,
) {
    st.outline.sort(line);
    close_search_session(st);
    // The walk owns the listing sort would reorder, so it ends first rather than racing it.
    if finish_search(out, st, true) {
        forget_rows(st, pool);
    }
    let table =
        iomount::mount_table().unwrap_or_else(|_| crate::backend::mountinfo::MountTable::empty());
    let remote = iomount::is_remote_in(&st.base, &table);
    let known = if by == "size"
        && st.held == Held::List
        && !crate::json::field_bool(line, "foldersByName")
        && crate::json::field_str(line, "folderSize").as_deref() != Some("items")
        && !remote
    {
        st.sort_sizes(crate::json::field_bool(line, "settle"))
    } else {
        Default::default()
    };
    let named = Named {
        by: by.to_string(),
        anchor: anchor.map(str::to_string),
        first: crate::json::field_usize(line, "first").filter(|&first| first > 0),
        own_writes: st.own_writes,
    };
    // A share's worker can outlive its deadline, so it works on a copy and the loop keeps the rows it holds.
    if remote {
        let mount = iomount::mount_key_in(&st.base, &table);
        let cap = gate.read_cap();
        return gate.read_lazy("sort", st.base.clone(), mount, None, || {
            let (base, mime) = (st.base.clone(), Arc::clone(&tb.mime));
            let (copy, request) = (st.listing.clone(), line.to_string());
            move |permit| {
                let path = base.clone();
                let done = iomount::call_paced_capped_in(
                    &path,
                    &table,
                    "sort",
                    iomount::BULK_DEADLINE,
                    Some(cap),
                    move |pace| {
                        let _permit = permit;
                        crate::backend::meta::with_pace(pace, || {
                            order(copy, &base, &mime, &request, &known, Some(pace))
                        })
                    },
                );
                listwork::Rows::Sort(Box::new(Remote { named, done }))
            }
        });
    }
    let held = std::mem::replace(&mut st.listing, Listing::with_reserve(0, 0));
    let (listing, sorted) = crate::backend::meta::reach::with_mounts(&table, || {
        order(held, &st.base, &tb.mime, line, &known, None)
    });
    match sorted {
        Ok(sorted) => {
            if let Some((start, first)) = publish(out, st, pool, &named, listing, &sorted) {
                write_window(out, st, start, first, tb);
            }
            out.flush().ok();
            listing::trim_after(st.listing.len());
        }
        Err(msg) => {
            st.listing = listing;
            refuse(out, named.by, msg);
        }
    }
}

// A remote order landed; when first rows are needed, publishing waits until they land so listed + rows stay paired.
pub(in crate::backend::run) fn land(
    out: &mut impl Write,
    st: &mut State,
    tb: &Tables,
    pool: &Pool,
    gate: &mut Gate,
    Remote { named, done }: Remote,
) {
    let (listing, sorted) = match done {
        Ok((listing, Ok(sorted))) => (listing, sorted),
        Ok((_, Err(msg))) => return refuse(out, named.by, msg),
        Err(error) => return say(out, &error_line(&error)),
    };
    if let Some(first) = named.first {
        let start = listing.first_start(&st.base, named.anchor.as_deref(), first);
        let pending = Pending {
            named,
            listing,
            sorted,
        };
        windowreq::away::ask_first(out, st, tb, pool, gate, start, first, pending);
        return;
    }
    publish(out, st, pool, &named, listing, &sorted);
    out.flush().ok();
    listing::trim_after(st.listing.len());
}

pub(crate) fn publish_pending(
    out: &mut impl Write,
    st: &mut State,
    pool: &Pool,
    pending: Pending,
) {
    publish(out, st, pool, &pending.named, pending.listing, &pending.sorted);
}

pub(crate) fn trim_after(rows: usize) {
    listing::trim_after(rows);
}

// A key that names no order is refused by name, so a client's sort mark can only describe the order it got.
fn refuse(out: &mut impl Write, by: String, msg: &str) {
    let error = FleaError {
        where_: "sort".to_string(),
        path: by,
        msg: msg.to_string(),
    };
    say(out, &error_line(&error));
}

// Adopts the new order and says it; the window its first rows need is the caller's to read.
fn publish(
    out: &mut impl Write,
    st: &mut State,
    pool: &Pool,
    named: &Named,
    listing: Listing,
    sorted: &Sorted,
) -> Option<(usize, usize)> {
    st.listing = listing;
    if named.own_writes != st.own_writes {
        st.listing.forget_unwatched_stats();
    }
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
    let anchor = named.anchor.as_deref();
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
    let first = named.first?;
    Some((st.listing.first_start(&st.base, anchor, first), first))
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
                crate::backend::watch::WatchLease::raw(-1),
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
                None,
            );
            let sorted = sorted.expect("sort succeeds");
            assert_eq!(sorted.dev, expected_dev + 1, "sort must reuse the listing's device");
            assert_eq!(sorted.writable, !expect_writable, "sort must reuse the listing's answer");
        }
    }
}
