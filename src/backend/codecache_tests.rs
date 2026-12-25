use super::*;
use crate::backend::codereq::response::{answer_in, jail_starts, reset_jail_starts};
use crate::backend::codereq::{bat_in, begin, Ask};
use crate::backend::testdir::TestDir;
use crate::backend::{sandbox, sandboxprobe};
use crate::json::escape;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

fn jailed_bat() -> Option<String> {
    let who = std::thread::current()
        .name()
        .unwrap_or("codecache test")
        .to_string();
    let found = if sandbox::available() {
        bat_in(&std::env::var_os("PATH").unwrap_or_default())
    } else {
        None
    };
    let Some(found) = found else {
        let _ = std::io::stderr()
            .write_all(format!("SKIP {who}: no bat, bwrap or prlimit on PATH here\n").as_bytes());
        return None;
    };
    if sandboxprobe::skipped() {
        return None;
    }
    Some(found)
}

fn file_ask(path: &Path, first: usize, count: usize) -> Ask {
    Ask::parse(&format!(
        r#"{{"c":"code","token":7,"slot":"look","path":"{}","first":{first},"count":{count}}}"#,
        escape(&path.to_string_lossy())
    ))
}

fn run_cached(store: &CodeCache, ask: &Ask, bat: &str) -> String {
    static NEXT_SLOT: AtomicU64 = AtomicU64::new(1);
    let slot = format!(
        "codecache-test-{}",
        NEXT_SLOT.fetch_add(1, Ordering::Relaxed)
    );
    let ticket = begin(&slot);
    let line = answer_in(ask, Some(bat), &ticket, store).expect("not superseded");
    ticket.discard();
    line
}

fn run_fresh(ask: &Ask, bat: &str) -> String {
    let fresh = CodeCache::with_idle(Duration::from_secs(30));
    run_cached(&fresh, ask, bat)
}

#[test]
fn scrolling_a_rust_file_doubles_the_prefix_and_limits_jail_starts() {
    let Some(bat) = jailed_bat() else { return };
    let dir = TestDir::new("codecache-rust");
    let mut src = String::from(
        "fn intro() {\n    let s = \"multi\nline\nstring\";\n    /* block\ncomment\nend */\n}\n",
    );
    for i in 1..=350 {
        src.push_str(&format!("fn f{i}(x: usize) -> usize {{ x + {i} }}\n"));
    }
    let path = dir.file("scroll.rs", &src);
    let store = CodeCache::with_idle(Duration::from_secs(30));
    // 16 contiguous 20-line windows (lines 1..320) double: 20 -> 40 -> 80 -> 160 -> 320 (5 starts),
    // then scrolling back up starts 0 more jails.
    let mut windows: Vec<(usize, usize)> = (0..16).map(|k| (k * 20 + 1, 20)).collect();
    windows.extend([(100, 20), (3, 15), (1, 20)]);

    reset_jail_starts();
    let mut got = Vec::new();
    for &(first, count) in &windows {
        got.push(run_cached(&store, &file_ask(&path, first, count), &bat));
    }
    assert_eq!(
        jail_starts(),
        5,
        "16 sequential windows plus scroll-back double 20->40->80->160->320 (5 jail starts)"
    );
    assert_eq!(store.covered(), Some(320));
    for (&(first, count), cached) in windows.iter().zip(&got) {
        assert_eq!(
            cached,
            &run_fresh(&file_ask(&path, first, count), &bat),
            "window {first}:+{count} must match byte for byte"
        );
    }
}

#[test]
fn jump_past_prefix_highlights_only_to_window_end_without_doubling() {
    let Some(bat) = jailed_bat() else { return };
    let dir = TestDir::new("codecache-jump");
    let src: String = (1..=300).map(|i| format!("fn f{i}() {{}}\n")).collect();
    let path = dir.file("jump.rs", &src);
    let store = CodeCache::with_idle(Duration::from_secs(30));

    reset_jail_starts();
    let _ = run_cached(&store, &file_ask(&path, 1, 50), &bat);
    assert_eq!(store.covered(), Some(50));
    // Jumping from covered=50 to 150..169 exceeds 2*50, so M stops at 169 (not 300).
    let jumped = run_cached(&store, &file_ask(&path, 150, 20), &bat);
    assert_eq!(store.covered(), Some(169));
    // Scrolling back inside 1..169 is a cache hit with zero extra jail starts.
    let back = run_cached(&store, &file_ask(&path, 80, 20), &bat);
    assert_eq!(jail_starts(), 2);
    assert_eq!(jumped, run_fresh(&file_ask(&path, 150, 20), &bat));
    assert_eq!(back, run_fresh(&file_ask(&path, 80, 20), &bat));
}

#[test]
fn scrolling_minified_and_refused_json_doubles_prefix_and_matches_output() {
    let Some(bat) = jailed_bat() else { return };
    let dir = TestDir::new("codecache-json");
    let items: Vec<String> = (0..40)
        .map(|i| format!(r#"{{"id":{i},"name":"item_{i}","ok":true}}"#))
        .collect();
    let min_path = dir.file("min.json", &format!("[{}]", items.join(",")));
    let store = CodeCache::with_idle(Duration::from_secs(30));

    reset_jail_starts();
    // 8 contiguous 20-line windows (lines 1..160): 20 -> 40 -> 80 -> 160 = 4 starts, then scroll back = 0.
    let mut windows: Vec<(usize, usize)> = (0..8).map(|k| (k * 20 + 1, 20)).collect();
    windows.push((1, 15));
    let mut got = Vec::new();
    for &(first, count) in &windows {
        got.push(run_cached(&store, &file_ask(&min_path, first, count), &bat));
    }
    assert_eq!(
        jail_starts(),
        4,
        "20->40->80->160 covers 8 windows in 4 starts"
    );
    for (&(first, count), cached) in windows.iter().zip(&got) {
        assert!(cached.contains(r#""formatted":true"#), "{cached}");
        assert_eq!(cached, &run_fresh(&file_ask(&min_path, first, count), &bat));
    }

    let bad_path = dir.file("bad.json", r#"{"a":[1,2,"#);
    reset_jail_starts();
    let b1 = run_cached(&store, &file_ask(&bad_path, 1, 20), &bat);
    let b2 = run_cached(&store, &file_ask(&bad_path, 1, 20), &bat);
    assert_eq!(
        jail_starts(),
        1,
        "1-line refused json completes on window 1"
    );
    let expected = run_fresh(&file_ask(&bad_path, 1, 20), &bat);
    assert!(!expected.contains(r#""formatted""#));
    assert_eq!((b1, b2), (expected.clone(), expected));
}

#[test]
fn switching_files_closing_or_editing_drops_the_cache() {
    let Some(bat) = jailed_bat() else { return };
    let dir = TestDir::new("codecache-evict");
    let a = dir.file("a.rs", "fn a1() {}\nfn a2() {}\nfn a3() {}\n");
    let b = dir.file("b.rs", "fn b1() {}\nfn b2() {}\n");
    let store = CodeCache::with_idle(Duration::from_secs(30));

    reset_jail_starts();
    let _ = run_cached(&store, &file_ask(&a, 1, 2), &bat);
    assert_eq!(store.covered(), Some(2));
    assert_eq!(jail_starts(), 1);

    // Same-length in-place edit must invalidate by content revision.
    std::fs::write(&a, "fn x1() {}\nfn x2() {}\nfn x3() {}\n").unwrap();
    let edited = run_cached(&store, &file_ask(&a, 2, 1), &bat);
    assert_eq!(jail_starts(), 2, "edited file must not reuse stale prefix");
    assert!(edited.contains("x2"), "{edited}");
    assert_eq!(store.covered(), None, "cold jump after edit stays bounded");

    // Switching to another file drops the cached prefix.
    let _ = run_cached(&store, &file_ask(&a, 1, 3), &bat);
    assert_eq!(store.covered(), Some(3));
    let _ = run_cached(&store, &file_ask(&b, 2, 1), &bat);
    assert_eq!(store.covered(), None);

    // Closing the preview (empty text) drops the cached prefix immediately.
    let _ = run_cached(&store, &file_ask(&a, 1, 3), &bat);
    assert_eq!(store.covered(), Some(3));
    let close = Ask::parse(r#"{"c":"code","token":9,"slot":"look","text":"","count":1}"#);
    let _ = run_cached(&store, &close, &bat);
    assert_eq!(store.covered(), None);
}

#[test]
fn literal_escape_bytes_keep_bounded_line_range_output() {
    let Some(bat) = jailed_bat() else { return };
    let dir = TestDir::new("codecache-esc");
    let path = dir.file("esc.rs", "let s = \"\x1b[31ma\nb\";\nlet z = 1;\n");
    let store = CodeCache::with_idle(Duration::from_secs(30));

    let w1 = run_cached(&store, &file_ask(&path, 1, 1), &bat);
    let w2 = run_cached(&store, &file_ask(&path, 2, 1), &bat);
    assert_eq!(
        store.covered(),
        None,
        "files with literal ESC bytes skip prefix caching"
    );
    assert_eq!(w1, run_fresh(&file_ask(&path, 1, 1), &bat));
    assert_eq!(w2, run_fresh(&file_ask(&path, 2, 1), &bat));
}

#[test]
fn over_cap_prefix_marks_capped_and_keeps_bounded_runs() {
    let store = CodeCache::with_idle(Duration::from_secs(30));
    let source = Source::File("/huge.rs".into());
    let turn = store.start(&source);
    assert!(matches!(
        store.lookup(&turn, 42, 1, 400),
        Look::Prefix {
            target: 400,
            known_total: None
        }
    ));

    let small = Arc::new(Prefix::new(b"a\n".repeat(400), 400, false, None));
    store.install(&turn, 42, small);
    assert_eq!(store.covered(), Some(400));

    let big = Arc::new(Prefix::new(vec![b'a'; CACHE_BYTES + 1], 800, false, None));
    store.install(&turn, 42, big);
    // Existing prefix stays valid for lines 1..400 while windows past 400 stay bounded.
    assert!(matches!(store.lookup(&turn, 42, 1, 400), Look::Hit(_)));
    assert!(matches!(
        store.lookup(&turn, 42, 401, 800),
        Look::Bounded { remember: false }
    ));
}

#[test]
fn idle_expiry_drops_the_cached_prefix() {
    let store = CodeCache::with_idle(Duration::from_millis(40));
    let source = Source::File("/idle.rs".into());
    let turn = store.start(&source);
    let data = Arc::new(Prefix::new(b"fn a() {}\n".to_vec(), 1, true, None));
    store.install(&turn, 7, data);
    assert_eq!(store.covered(), Some(1));

    let deadline = Instant::now() + Duration::from_secs(2);
    while store.covered().is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        store.covered(),
        None,
        "reaper must drop cached prefix after idle timeout"
    );
    assert!(matches!(
        store.lookup(&turn, 7, 1, 1),
        Look::Prefix {
            target: 1,
            known_total: None
        }
    ));
}

#[test]
fn stale_turn_cannot_overwrite_newer_file_cache() {
    let store = CodeCache::with_idle(Duration::from_secs(30));
    let a = Source::File("/a.rs".into());
    let b = Source::File("/b.rs".into());
    let turn_a = store.start(&a);
    let turn_b = store.start(&b);

    store.remember(&turn_a, 1);
    store.install(
        &turn_a,
        1,
        Arc::new(Prefix::new(b"a\n".to_vec(), 1, true, None)),
    );
    assert_eq!(
        store.covered(),
        None,
        "older turn must not install over newer file"
    );
    assert!(matches!(
        store.lookup(&turn_b, 2, 1, 1),
        Look::Prefix {
            target: 1,
            known_total: None
        }
    ));
}

#[test]
fn max_valid_styled_range_answers_without_overflow_panic() {
    let dir = TestDir::new("codecache-max-range");
    let path = dir.file("edge.rs", "fn main() {}\n");
    let store = CodeCache::with_idle(Duration::from_secs(30));
    let bat = (sandbox::available() && !sandboxprobe::skipped())
        .then(|| bat_in(&std::env::var_os("PATH").unwrap_or_default()))
        .flatten();
    let probe_bat = bat.as_deref().unwrap_or("/nonexistent-bat");

    for (first, count) in [(usize::MAX, 1), (usize::MAX - 1, 2)] {
        let line = run_cached(&store, &file_ask(&path, first, count), probe_bat);
        assert!(line.contains(r#""t":"code""#), "{line}");
        if bat.is_some() {
            assert!(line.contains(r#""state":"styled""#), "{line}");
            assert!(line.contains(r#""lines":[]"#), "{line}");
        }
    }
    if let Some(bat) = bat {
        let _ = run_cached(&store, &file_ask(&path, 1, 1), &bat);
        assert_eq!(store.covered(), Some(1));
        let hit = run_cached(&store, &file_ask(&path, usize::MAX, 1), &bat);
        assert!(hit.contains(r#""state":"styled""#), "{hit}");
        assert!(hit.contains(r#""lines":[]"#), "{hit}");
    }
}

#[test]
fn codeclose_request_parses_and_drops_cache_and_cancels_slot() {
    use crate::backend::proto::{parse_request, Request};
    assert!(matches!(
        parse_request(r#"{"c":"codeclose","slot":"look"}"#),
        Request::CodeClose { slot } if slot == "look"
    ));
    assert!(matches!(
        parse_request(r#"{"c":"codeclose"}"#),
        Request::CodeClose { slot } if slot.is_empty()
    ));

    let store = CodeCache::with_idle(Duration::from_secs(30));
    let ask = Ask::parse(r#"{"c":"code","token":1,"slot":"look","path":"/tmp/a.rs","first":1,"count":10}"#);
    let turn = store.start(&ask.source);
    let prefix = std::sync::Arc::new(super::Prefix::new(b"fn a() {}\n".to_vec(), 1, true, None));
    store.install(&turn, 1, prefix);
    assert_eq!(store.covered(), Some(1));

    let ticket = begin("code:test-close-slot");
    assert!(!ticket.superseded());
    crate::backend::codereq::close_in("test-close-slot", &store);
    assert!(ticket.superseded(), "codeclose must cancel an in-flight ticket on the same slot");
    assert_eq!(store.covered(), None, "codeclose must drop the cached prefix immediately");
    ticket.discard();
}
