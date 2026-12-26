use super::*;
use crate::backend::{
    aliases::Aliases,
    events::channel,
    icons::Names,
    iomount,
    listing::Listing,
    mime::Db,
    state::Tables,
    testdir::TestDir,
    thumbcache,
    thumbs::{self, Pool},
    thumbspec::Thumbnailers,
    thumbwrite,
};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);

struct StuckMount(PathBuf);

impl StuckMount {
    fn hold(mount: PathBuf) -> Self {
        iomount::mark_stuck(&mount);
        Self(mount)
    }
}

impl Drop for StuckMount {
    fn drop(&mut self) {
        iomount::clear_stuck(&self.0);
    }
}

fn fake_mountinfo(remote: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - nfs server:/share rw\n",
        remote.display()
    )
}

fn tables() -> Tables {
    let aliases = Arc::new(Aliases::from_str(""));
    let thumbs = Arc::new(Thumbnailers::from_entries(
        &[(
            "pic.thumbnailer".into(),
            "[Thumbnailer Entry]\nExec=/bin/true %i %o %s\nMimeType=image/jpeg;\n".into(),
        )],
        &aliases,
    ));
    Tables {
        mime: Arc::new(Db::load()).into(),
        icons: Arc::new(Names::load()).into(),
        aliases: aliases.into(),
        thumbs: thumbs.into(),
        kinds: std::cell::RefCell::new(crate::backend::kind::Kinds::new()),
        formats: Arc::new(crate::backend::archive::Formats::probe()).into(),
    }
}

#[test]
fn remote_link_thumbnail_leaves_the_request_loop_without_sync_stat() {
    let d = TestDir::new("thumb-remote-link-offloop");
    let remote = d.dir("remote");
    let target = d.file("remote/photo.jpg", "not decoded");
    let link = remote.join("link.jpg");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let txt_link = remote.join("link.txt");
    std::os::unix::fs::symlink(&target, &txt_link).unwrap();
    let _body = iomount::test_hold_body(fake_mountinfo(&remote));

    let tb = tables();
    let (events, _) = channel();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
    let pool = Pool::idle();
    let cache = Cache::at(d.join("cache"));
    st.base = remote.clone();
    let mut l = Listing::new();
    l.push("link.jpg", false);
    l.push("link.txt", false);
    st.listing = l;
    let m0 = std::fs::symlink_metadata(&link).unwrap();
    let m1 = std::fs::symlink_metadata(&txt_link).unwrap();
    st.window_meta.insert(0, (m0.mode(), m0.mtime(), false));
    st.window_meta.insert(1, (m1.mode(), m1.mtime(), false));

    iomount::test_reset();
    let mut out = Vec::new();
    thumb_rows(&mut out, &[0, 1], &mut st, &tb, &pool, &cache, false);
    assert_eq!(
        iomount::test_calls(),
        0,
        "remote symlink thumbnail requests must not run sync iomount stats on the request loop"
    );
    let line = String::from_utf8(out).unwrap();
    assert!(
        line.contains(r#""row":1,"file":"""#),
        "non-thumbnailable symlink answers empty immediately: {line}"
    );
    assert_eq!(st.outstanding, 1, "only the thumbnailable remote link queues");
    let queued = pool.cancel_all();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].path, link);
    assert_eq!(
        identity::target_stat(queued[0].replies.as_ref().unwrap()),
        identity::TargetStat::Resolve
    );
    for job in queued {
        forget_one(&mut st, &job.path);
    }
}

#[test]
fn remote_link_worker_serves_cached_target_mtime_and_fails_closed_when_stuck() {
    let d = TestDir::new("thumb-remote-link-worker");
    let remote = d.dir("remote");
    let target = d.file("remote/photo.jpg", "bytes");
    let past = std::time::UNIX_EPOCH + Duration::from_secs(946_684_800);
    std::fs::File::options()
        .write(true)
        .open(&target)
        .unwrap()
        .set_modified(past)
        .unwrap();
    let link = remote.join("link.jpg");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let target_mtime = std::fs::metadata(&target).unwrap().mtime();
    let link_mtime = std::fs::symlink_metadata(&link).unwrap().mtime();
    assert_ne!(target_mtime, link_mtime);

    let tb = tables();
    let cache_root = d.join("cache");
    let cache = Cache::at(cache_root.clone());
    let uri = thumbcache::uri_for(&link);
    let large = cache.large_path(&uri);
    std::fs::create_dir_all(large.parent().unwrap()).unwrap();
    thumbwrite::write_marker(&large, &uri, target_mtime, None).unwrap();

    let (events, _) = channel();
    let (done_tx, done_rx) = mpsc::channel();
    let pool = Pool::new(
        1,
        done_tx,
        cache_root,
        Arc::clone(&tb.aliases),
        Arc::clone(&tb.thumbs),
    );
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
    st.base = remote.clone();
    let mut l = Listing::new();
    l.push("link.jpg", false);
    st.listing = l;
    let m0 = std::fs::symlink_metadata(&link).unwrap();
    st.window_meta.insert(0, (m0.mode(), m0.mtime(), false));

    let _body = iomount::test_hold_body(fake_mountinfo(&remote));

    // 1. Healthy remote link under cacheOnly hits the target-mtime cache entry on the pool worker.
    let mut out = Vec::new();
    thumb_rows(&mut out, &[0], &mut st, &tb, &pool, &cache, true);
    let done = done_rx.recv_timeout(WAIT).expect("pool worker resolves remote link");
    report_done(&mut out, &mut st, &pool, done);
    let line = String::from_utf8(out).unwrap();
    assert!(
        line.contains(&large.to_string_lossy().into_owned()),
        "worker must serve cache hit keyed on target mtime: {line}"
    );
    assert_eq!(st.outstanding, 0);

    // 2. Mount becoming stuck after queueing fails closed in run_job without touching disk.
    let idle = Pool::idle();
    let mut out = Vec::new();
    thumb_rows(&mut out, &[0], &mut st, &tb, &idle, &cache, true);
    let mut queued = idle.cancel_all();
    assert_eq!(queued.len(), 1);
    let _stuck = StuckMount::hold(remote.clone());
    let mut job = queued.pop().unwrap();
    let worker_tables = thumbs::Tables {
        aliases: Arc::clone(&tb.aliases),
        specs: Arc::clone(&tb.thumbs),
        cache: Cache::at(d.join("cache")),
        worker: None,
    };
    let outcome = thumbs::run_job(&worker_tables, &mut job);
    assert!(
        matches!(outcome, thumbs::Outcome::Failed),
        "stuck remote link must fail closed in run_job"
    );
    report_done(
        &mut out,
        &mut st,
        &idle,
        thumbs::Done {
            replies: job.replies,
            path: job.path,
            mtime: job.mtime,
            trash_identity: job.trash_identity,
            result: outcome,
            ms: 0.0,
            trace: None,
        },
    );
    let line = String::from_utf8(out).unwrap();
    assert!(
        line.contains(r#""row":0,"file":"""#),
        "stuck remote link emits empty thumbed reply: {line}"
    );
    assert_eq!(st.outstanding, 0);

    // 3. Once the mount is stuck, thumb_rows fails fast without queueing another job.
    let mut out = Vec::new();
    thumb_rows(&mut out, &[0], &mut st, &tb, &idle, &cache, false);
    assert_eq!(idle.pending(), 0, "already-stuck mount queues nothing");
    let line = String::from_utf8(out).unwrap();
    assert!(
        line.contains(r#""row":0,"file":"""#),
        "already-stuck mount answers empty immediately: {line}"
    );
}

// One local folder with link.jpg pointing at a file on the fake remote mount.
fn linked_state(d: &TestDir) -> (State, PathBuf, String) {
    let remote = d.dir("remote");
    let target = d.file("remote/photo.jpg", "not decoded");
    let local = d.dir("local");
    let link = local.join("link.jpg");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let (events, _) = channel();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
    st.base = local;
    let mut l = Listing::new();
    l.push("link.jpg", false);
    st.listing = l;
    (st, link, fake_mountinfo(&remote))
}

fn see(st: &mut State, link: &Path) {
    let meta = std::fs::symlink_metadata(link).unwrap();
    st.window_meta.insert(0, (meta.mode(), meta.mtime(), false));
}

fn ask(st: &mut State, tb: &Tables, pool: &Pool, cache: &Cache, modes: (bool, bool), token: Option<&str>) -> String {
    let identity = token.map(|token| identity::Tag {
        token: token.into(),
        path: st.listing.path(&st.base, 0).to_string_lossy().into_owned(),
        listing: st.generation,
    });
    let mut out = Vec::new();
    let options = identity::Options { cache_only: modes.0, refresh: modes.1, identity };
    thumb_rows(&mut out, &[0], st, tb, pool, cache, options);
    String::from_utf8(out).unwrap()
}

fn finish(st: &mut State, pool: &Pool, job: thumbs::Job, result: thumbs::Outcome) -> String {
    let mut out = Vec::new();
    let done = thumbs::Done {
        replies: job.replies,
        path: job.path,
        mtime: job.mtime,
        trash_identity: job.trash_identity,
        result,
        ms: 0.0,
        trace: None,
    };
    report_done(&mut out, st, pool, done);
    String::from_utf8(out).unwrap()
}

fn mode_of(job: &thumbs::Job) -> identity::TargetStat {
    identity::target_stat(job.replies.as_ref().unwrap())
}

#[test]
fn a_local_link_to_a_server_file_leaves_the_request_loop() {
    let d = TestDir::new("thumb-local-link-remote-target");
    let (mut st, link, body) = linked_state(&d);
    let _body = iomount::test_hold_body(body);
    see(&mut st, &link);
    let (tb, pool, cache) = (tables(), Pool::idle(), Cache::at(d.join("cache")));
    iomount::test_reset();
    assert_eq!(ask(&mut st, &tb, &pool, &cache, (false, false), None), "");
    assert_eq!(iomount::test_calls(), 0, "the server is asked on a worker, never on the loop");
    let queued = pool.cancel_all();
    assert_eq!(queued.iter().map(mode_of).collect::<Vec<_>>(), [identity::TargetStat::Resolve]);
}

#[test]
fn a_request_that_needs_more_than_the_waiting_job_gets_its_own_job() {
    use identity::TargetStat::{CacheOnly, Refresh, Resolve};
    // cacheOnly then full, and full then refresh, with tagged and with plain requests.
    for (first, second, modes) in [
        ((true, false), (false, false), [CacheOnly, Resolve]),
        ((false, false), (false, true), [Resolve, Refresh]),
    ] {
        for tokens in [[None, None], [Some("grid"), Some("preview")]] {
            let d = TestDir::new("thumb-remote-stronger");
            let (mut st, link, body) = linked_state(&d);
            let _body = iomount::test_hold_body(body);
            see(&mut st, &link);
            let (tb, pool, cache) = (tables(), Pool::idle(), Cache::at(d.join("cache")));
            assert_eq!(ask(&mut st, &tb, &pool, &cache, first, tokens[0]), "");
            assert_eq!(ask(&mut st, &tb, &pool, &cache, second, tokens[1]), "");
            // The same or a smaller request joins the stronger job.
            assert_eq!(ask(&mut st, &tb, &pool, &cache, second, tokens[1]), "");
            assert_eq!(ask(&mut st, &tb, &pool, &cache, first, tokens[1]), "");
            let mut queued = pool.cancel_all();
            assert_eq!(queued.iter().map(mode_of).collect::<Vec<_>>(), modes);
            assert_eq!((st.outstanding, st.asked.len()), (2, 1));

            let strong = queued.pop().unwrap();
            let weak = finish(&mut st, &pool, queued.pop().unwrap(), thumbs::Outcome::Failed);
            assert!(!weak.contains("preview"), "the weaker job never answers the stronger request: {weak}");
            assert_eq!(weak.lines().count(), usize::from(tokens[0].is_some()), "{weak}");
            let full = finish(&mut st, &pool, strong, thumbs::Outcome::Ready(d.join("made.png")));
            assert!(full.lines().all(|line| line.contains("made.png")), "{full}");
            assert_eq!(full.contains("preview"), tokens[1].is_some(), "{full}");
            assert_eq!((st.outstanding, st.asked.len()), (0, 0));
        }
    }
}

#[test]
fn a_request_after_the_window_arrives_joins_the_job_queued_before_it() {
    let d = TestDir::new("thumb-remote-before-window");
    let (mut st, link, body) = linked_state(&d);
    let _body = iomount::test_hold_body(body);
    let (tb, pool, cache) = (tables(), Pool::idle(), Cache::at(d.join("cache")));
    assert_eq!(ask(&mut st, &tb, &pool, &cache, (false, false), Some("early")), "");
    see(&mut st, &link);
    assert_eq!(ask(&mut st, &tb, &pool, &cache, (false, false), Some("late")), "", "no empty answer while the picture is made");
    let mut queued = pool.cancel_all();
    assert_eq!(queued.len(), 1);
    let line = finish(&mut st, &pool, queued.pop().unwrap(), thumbs::Outcome::Ready(d.join("made.png")));
    assert!(line.contains("early") && line.contains("late"), "{line}");
}

#[test]
fn a_refresh_under_cache_only_answers_empty_at_once_for_a_server_link() {
    let d = TestDir::new("thumb-remote-cacheonly-refresh");
    let (mut st, link, body) = linked_state(&d);
    let _body = iomount::test_hold_body(body);
    see(&mut st, &link);
    let (tb, pool, cache) = (tables(), Pool::idle(), Cache::at(d.join("cache")));
    let line = ask(&mut st, &tb, &pool, &cache, (true, true), None);
    assert!(line.contains(r#""row":0,"file":"""#), "{line}");
    assert_eq!((pool.pending(), st.outstanding), (0, 0));
}
