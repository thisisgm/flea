use super::meta::Meta;
use super::proto::error_line;
use super::run::say;
use super::state::{Held, State, Tables};
use crate::error::FleaError;
use std::io::Write;

pub fn write_window(out: &mut impl Write, st: &mut State, start: usize, count: usize, tb: &Tables) {
    write_window_gen(out, st, start, count, tb, None);
}

// A session answer's window, stamped with the query gen beside the listing stamp.
pub fn write_window_gen(
    out: &mut impl Write,
    st: &mut State,
    start: usize,
    count: usize,
    tb: &Tables,
    r#gen: Option<usize>,
) {
    write_window_gen_touched(out, st, start, count, tb, r#gen, None);
}

pub(crate) fn write_window_gen_touched(
    out: &mut impl Write,
    st: &mut State,
    start: usize,
    count: usize,
    tb: &Tables,
    r#gen: Option<usize>,
    touched: Option<&std::collections::BTreeSet<std::path::PathBuf>>,
) {
    let start = st.window_start(start);
    let read = window_metas_touched(st, start, count, touched);
    put_window(out, st, start, count, tb, r#gen, read);
}

// The answer a window's read makes, whichever thread read it.
fn put_window(
    out: &mut impl Write,
    st: &mut State,
    start: usize,
    count: usize,
    tb: &Tables,
    r#gen: Option<usize>,
    read: Result<(Vec<Meta>, f64), FleaError>,
) {
    let (metas, ms, failure) = match read {
        Ok((metas, ms)) => (metas, ms, None),
        // A failed stat still answers its rows, each with the zeroes a lost stat renders, so a listing hold never waits on rows that cannot come.
        Err(error) => (
            super::meta::lost_window(&st.listing, start, count),
            0.0,
            Some(error),
        ),
    };
    let end = start.saturating_add(metas.len());
    // Zeroes from a failed stat are never cached, so the next window over these rows asks the mount again.
    if failure.is_none() {
        for (i, m) in metas.iter().enumerate() {
            st.window_meta
                .insert(start + i, (m.mode, m.mtime, m.target_is_dir));
        }
        // Sample window: start 0 with 3 metas keeps keys 0..3, so a scrolled-past window never grows the map.
        st.window_meta.retain(|&row, _| row >= start && row < end);
    }
    let line = window_line(st, tb, &metas, start, ms);
    match r#gen {
        Some(r#gen) => writeln!(
            out,
            "{}",
            super::answersizes::with_sizes(
                super::rowguard::stamped_gen(line, st.generation, r#gen),
                &st.dirsizes,
                start..end
            )
        )
        .ok(),
        None => writeln!(out, "{}", super::rowguard::stamped(line, st.generation)).ok(),
    };
    // The rows end the listing hold first, then the error names the mount once.
    if let Some(error) = failure {
        say(out, &error_line(&error));
    }
}

// Cached search rows share the same serializer, including response-local kind indices; an empty window demands no row service.
pub(crate) fn window_line(
    st: &mut State,
    tb: &Tables,
    metas: &[Meta],
    start: usize,
    ms: f64,
) -> String {
    if st.held == Held::Walk && !metas.is_empty()
        && let Some(session) = st.search_session.as_mut()
            && st.base == session.scope {
                return super::rows::rows_line_cached(
                    &st.base,
                    &session.body,
                    &st.listing,
                    metas,
                    crate::backend::rows::Window { start, ms },
                    crate::backend::rows::Services {
                        mime: &tb.mime,
                        icons: &tb.icons,
                        aliases: &tb.aliases,
                        thumbs: &tb.thumbs,
                        kinds: &mut tb.kinds.borrow_mut(),
                    },
                    &mut session.row_cache,
                );
            }
    tb.rows_line(&st.base, &st.listing, metas, start, ms)
}

// One window's metas: remoteness is decided before anything is moved, so a local window stats inline with no clone and a remote one moves only its rows to the worker.
#[cfg(test)]
pub(crate) fn window_metas(
    st: &mut State,
    start: usize,
    count: usize,
) -> Result<(Vec<Meta>, f64), FleaError> {
    window_metas_touched(st, start, count, None)
}

fn window_metas_touched(
    st: &mut State,
    start: usize,
    count: usize,
    touched: Option<&std::collections::BTreeSet<std::path::PathBuf>>,
) -> Result<(Vec<Meta>, f64), FleaError> {
    if count == 0 {
        return Ok((Vec::new(), 0.0));
    }
    let metas = match read_touched(st, start, count, touched)? {
        Read::Here(metas, ms) => (metas, ms),
        Read::Away(stat) => stat.run(None)?,
    };
    Ok(with_links(st, start, metas))
}

fn with_links(st: &State, start: usize, (mut metas, mut ms): (Vec<Meta>, f64)) -> (Vec<Meta>, f64) {
    if st.listing.search_links {
        let began = std::time::Instant::now();
        search_links::resolve(&st.base, &st.listing, start, &mut metas);
        ms += began.elapsed().as_secs_f64() * 1000.0;
    }
    (metas, ms)
}

#[path = "search_window_links.rs"]
pub(super) mod search_links;

#[path = "windowaway.rs"]
pub(crate) mod away;

// A window already statted, or the stat a remote folder owes, which its caller runs on the loop or off it.
enum Read {
    Here(Vec<Meta>, f64),
    Away(Stat),
}

// The window's own rows and nothing else, so no listing is cloned for the mount's worker.
struct Stat {
    base: std::path::PathBuf,
    table: std::sync::Arc<super::mountinfo::MountTable>,
    rows: Vec<super::meta::WindowRow>,
    threaded: bool,
}

impl Stat {
    fn mount(&self) -> std::path::PathBuf {
        super::iomount::mount_key_in(&self.base, &self.table)
    }

    fn run(
        self,
        permit: Option<super::listwork::RowPermit>,
    ) -> Result<(Vec<Meta>, f64), FleaError> {
        let Stat {
            base,
            table,
            rows,
            threaded,
        } = self;
        super::iomount::call_in(&base.clone(), &table, "window", move || {
            let _permit = permit;
            #[cfg(test)]
            super::scanhold::held(&base.to_string_lossy(), super::scanhold::Stage::Rows);
            super::meta::stat_window_rows(&base, &rows, threaded)
        })
    }
}

fn read(st: &mut State, start: usize, count: usize) -> Result<Read, FleaError> {
    read_touched(st, start, count, None)
}

fn read_touched(
    st: &mut State,
    start: usize,
    count: usize,
    touched: Option<&std::collections::BTreeSet<std::path::PathBuf>>,
) -> Result<Read, FleaError> {
    let snap = super::iomount::mount_snapshot().map_err(|err| mountinfo_failure(&st.base, err))?;
    let remote = super::iomount::is_remote_in(&st.base, &snap.table);
    if st.held == Held::Walk
        && let Some(session) = st.search_session.as_mut()
        && st.base == session.scope
        && !remote
    {
        let (metas, ms) = match touched {
            Some(touched) => session.row_cache.window_touched(
                &st.base,
                &st.listing,
                start,
                count,
                &snap.body,
                touched,
            ),
            None => session
                .row_cache
                .window(&st.base, &st.listing, start, count, &snap.body),
        };
        return Ok(Read::Here(metas, ms));
    }
    read_with_snapshot(&st.base, &st.listing, start, count, remote, &snap)
}

fn read_listing(
    base: &std::path::Path,
    listing: &super::listing::Listing,
    start: usize,
    count: usize,
) -> Result<Read, FleaError> {
    let snap = super::iomount::mount_snapshot().map_err(|err| mountinfo_failure(base, err))?;
    let remote = super::iomount::is_remote_in(base, &snap.table);
    read_with_snapshot(base, listing, start, count, remote, &snap)
}

// A search window whose rows are all cached in gio_meta answers inline without a mount worker.
fn cached_gio_search_window(
    listing: &super::listing::Listing,
    start: usize,
    count: usize,
) -> Option<(Vec<Meta>, f64)> {
    if !listing.search_links {
        return None;
    }
    let end = start.saturating_add(count).min(listing.len());
    let start = start.min(end);
    if start == end {
        return Some((Vec::new(), 0.0));
    }
    if listing.gio_meta.is_empty() {
        return None;
    }
    let mut metas = Vec::with_capacity(end - start);
    for i in start..end {
        let g = listing.gio_for(i)?;
        metas.push(Meta {
            ino: None,
            birth: None,
            size: g.size,
            mtime: g.mtime,
            mode: g.mode,
            target_is_dir: false,
            target: listing.gio_target(g.name_off).to_string(),
            dev: listing.base_dev,
        });
    }
    Some((metas, 0.0))
}

fn read_with_snapshot(
    base: &std::path::Path,
    listing: &super::listing::Listing,
    start: usize,
    count: usize,
    remote: bool,
    snap: &super::iomount::MountSnapshot,
) -> Result<Read, FleaError> {
    if remote {
        if let Some((metas, ms)) = cached_gio_search_window(listing, start, count) {
            return Ok(Read::Here(metas, ms));
        }
        Ok(Read::Away(Stat {
            base: base.to_path_buf(),
            rows: super::meta::window_rows(listing, start, count),
            threaded: listing.threaded_cached_with(&snap.body),
            table: std::sync::Arc::clone(&snap.table),
        }))
    } else {
        let (metas, ms) = super::meta::stat_range(base, listing, start, count);
        Ok(Read::Here(metas, ms))
    }
}

fn mountinfo_failure(base: &std::path::Path, err: std::io::Error) -> FleaError {
    FleaError {
        where_: "window".into(),
        path: base.to_string_lossy().into_owned(),
        msg: format!("/proc/self/mountinfo: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_mountinfo_failure_preserves_the_path_and_cause() {
        let dir = super::super::testdir::TestDir::new("window-mount-table");
        let (events, _rx) = super::super::events::channel();
        let mut state = State::new(super::super::dirsizeworker::Worker::new(events));
        state.base = dir.path().to_path_buf();
        let error = super::super::iomount::with_mountinfo_failure(|| {
            match window_metas(&mut state, 0, 1) {
                Ok(_) => panic!("window_metas must report the mount table read failure"),
                Err(error) => error,
            }
        });
        let reply = error_line(&error);
        assert_eq!(
            crate::json::field_str(&reply, "where").as_deref(),
            Some("window")
        );
        assert_eq!(
            crate::json::field_str(&reply, "path").as_deref(),
            dir.path().to_str()
        );
        assert_eq!(
            crate::json::field_str(&reply, "msg").as_deref(),
            Some("/proc/self/mountinfo: fixture mount table read failed")
        );
    }

    #[test]
    fn cached_gvfs_search_window_answers_inline_on_stuck_mount() {
        struct ClearStuck(std::path::PathBuf);
        impl Drop for ClearStuck {
            fn drop(&mut self) {
                super::super::iomount::clear_stuck(&self.0);
            }
        }
        let dir = super::super::testdir::TestDir::new("window-cached-gvfs");
        let bridge = dir.dir("bridge");
        let share = dir.dir("bridge/smb-share:server=nas,share=lab");
        super::super::gvfsroot::with_test_bridge(bridge.to_str().unwrap(), || {
            let mount = super::super::extclass::gvfs_root(&share).unwrap();
            super::super::iomount::mark_stuck(&mount);
            let _clear = ClearStuck(mount);
            let (events, _rx) = super::super::events::channel();
            let mut state = State::new(super::super::dirsizeworker::Worker::new(events));
            state.base = share.clone();
            state.listing.search_links = true;
            state.listing.base_dev = 77;
            let rows = vec![
                ("doc.txt".to_string(), false, false),
                ("shortcut".to_string(), false, false),
            ];
            let gio_rows = vec![
                (
                    0,
                    super::super::searchread::GioStat {
                        mode: 0o100644,
                        size: 1234,
                        mtime: 9999,
                    },
                    false,
                    String::new(),
                ),
                (
                    1,
                    super::super::searchread::GioStat {
                        mode: 0o120777,
                        size: 4,
                        mtime: 8888,
                    },
                    true,
                    "doc.txt".to_string(),
                ),
            ];
            state.listing.push_search_rows(&rows, &gio_rows);
            assert!(matches!(read(&mut state, 0, 2).unwrap(), Read::Here(..)));
            let (metas, _) = window_metas(&mut state, 0, 2).expect("cached search window must bypass stuck mount");
            assert_eq!(metas.len(), 2);
            assert_eq!((metas[0].size, metas[0].mtime, metas[0].mode, metas[0].dev), (1234, 9999, 0o100644, 77));
            assert_eq!((metas[1].size, metas[1].mtime, metas[1].target.as_str()), (4, 8888, "doc.txt"));

            // Uncached rows still route through the remote mount worker.
            let uncached = vec![("uncached.txt".to_string(), false, false)];
            state.listing.push_search_rows(&uncached, &[]);
            assert!(matches!(read(&mut state, 2, 1).unwrap(), Read::Away(..)));
            assert!(window_metas(&mut state, 2, 1).is_err());
        });
    }
}
