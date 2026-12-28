//! The shared backend end to end, over the portable adapter: requests in, lines out, files on a real disk.
mod files;
mod order;

use super::kinds::Kind;
use super::platform::{Os, Platform};
use super::server::Server;
use super::walk::{walk, Node, Visitor};
use super::wire::Out;
use crate::jsondoc::{self, Json};
use std::io::Write;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// A folder of its own per test, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static SERIAL: AtomicU32 = AtomicU32::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("flea-native-{}-{serial}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The plain spelling: Windows canonicalizes to one the wire does not use.
        Self(Os::to_native(&Os::to_wire(&dir.canonicalize().unwrap())).unwrap())
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn wire(&self, name: &str) -> String {
        format!("{}/{name}", Os::to_wire(&self.0))
            .trim_end_matches('/')
            .to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Sends every line, waits for all the work behind them and answers what came back.
fn serve(lines: &[String]) -> Vec<Json> {
    let sink = Sink::default();
    Server::new(Out::new(sink.clone())).serve((lines.join("\n") + "\n").as_bytes());
    let text = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    text.lines()
        .map(|line| jsondoc::parse(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect()
}

fn of<'a>(replies: &'a [Json], kind: &str) -> Vec<&'a Json> {
    replies
        .iter()
        .filter(|reply| reply.get("t").and_then(Json::as_str) == Some(kind))
        .collect()
}

fn text<'a>(doc: &'a Json, key: &str) -> &'a str {
    doc.get(key)
        .and_then(Json::as_str)
        .unwrap_or_else(|| panic!("no {key} in {}", jsondoc::render_compact(doc)))
}

fn count(doc: &Json, key: &str) -> usize {
    doc.get(key)
        .and_then(Json::as_f64)
        .unwrap_or_else(|| panic!("no {key}")) as usize
}

fn names(rows: &Json) -> Vec<&str> {
    rows.get("rows")
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .map(|row| text(row, "n"))
        .collect()
}

/// Something the wire has to escape, or at least carry, in a name this system takes.
const ODD: &str = if cfg!(windows) { "\u{e9}" } else { "\"q" };

fn list(dir: &str) -> String {
    format!(r#"{{"c":"list","path":"{dir}"}}"#)
}

#[test]
fn an_extension_names_its_kind_in_any_case() {
    for (name, icon) in [
        ("a.PNG", "image"),
        ("a.tar.gz", "archive"),
        (".gitignore", "file"),
        ("a.toolong", "file"),
        ("x", "file"),
    ] {
        assert_eq!(Kind::of(name, false).icon(), icon, "{name}");
    }
    assert_eq!(Kind::of("a.png", true).icon(), "folder");
}

#[test]
fn a_window_is_the_slice_it_names() {
    let scratch = Scratch::new();
    for at in 0..200 {
        scratch.file(&format!("f{at:03}{ODD}"), "");
    }
    let replies = serve(&[
        list(&scratch.wire("")),
        r#"{"c":"window","start":150,"count":3}"#.into(),
        r#"{"c":"window","start":500,"count":3}"#.into(),
    ]);
    assert_eq!(count(of(&replies, "listed")[0], "n"), 200);
    let rows = of(&replies, "rows");
    assert_eq!(names(rows[0]).len(), 120);
    assert_eq!(
        names(rows[1]),
        [150, 151, 152].map(|at| format!("f{at}{ODD}"))
    );
    assert!(names(rows[2]).is_empty());
    assert_eq!(count(rows[1], "listing"), count(rows[0], "listing"));
}

#[test]
fn folders_unfold_in_place_and_stay_open_through_a_sort() {
    let scratch = Scratch::new();
    scratch.file("sub/inner.rs", "xx");
    scratch.file("sub/deep/leaf", "");
    scratch.file("top", "");
    let replies = serve(&[
        list(&scratch.wire("")),
        r#"{"c":"outline","rows":[0],"open":true}"#.into(),
        r#"{"c":"sort","by":"size","desc":true}"#.into(),
        r#"{"c":"outline","rows":[0],"open":false}"#.into(),
    ]);
    let rows = of(&replies, "rows");
    assert_eq!(names(rows[0]), ["sub", "top"]);
    assert_eq!(names(rows[1]), ["sub", "sub/deep", "sub/inner.rs", "top"]);
    assert_eq!(names(rows[2]), ["sub", "sub/deep", "sub/inner.rs", "top"]);
    assert_eq!(names(rows[3]), ["sub", "top"]);
    let open = of(&replies, "listed")[1]
        .get("open")
        .and_then(Json::as_array)
        .unwrap();
    assert_eq!(text(&open[0], "n"), "sub");
}

struct Count(usize);

impl Visitor<()> for Count {
    fn entry(
        &mut self,
        _: &Node<()>,
        _: &super::platform::DirEntry<'_>,
    ) -> ControlFlow<(), Option<()>> {
        self.0 += 1;
        ControlFlow::Continue(Some(()))
    }
}

#[test]
fn a_wide_walk_visits_everything_once() {
    let scratch = Scratch::new();
    for at in 0..40 {
        for inner in 0..5 {
            scratch.file(&format!("d{at}/e{inner}/f"), "");
        }
    }
    for _ in 0..20 {
        let seen = walk(super::walk::root(&scratch.0), &|| false, || Count(0));
        assert_eq!(
            seen.iter().map(|part| part.0).sum::<usize>(),
            40 + 200 + 200
        );
    }
    assert_eq!(
        walk(super::walk::root(&scratch.0), &|| true, || Count(0))
            .iter()
            .map(|part| part.0)
            .sum::<usize>(),
        0
    );
}

#[test]
fn a_search_ranks_and_narrows() {
    let scratch = Scratch::new();
    for name in [
        "src/needle.rs",
        "src/big-needle.rs",
        "needle/other",
        "src/xneedlex",
        "plain",
    ] {
        scratch.file(name, "");
    }
    let search = |query: &str| {
        let replies = serve(&[format!(
            r#"{{"c":"search","path":"{}","query":"{query}"}}"#,
            scratch.wire("")
        )]);
        names(of(&replies, "rows")[0]).join(" ")
    };
    assert_eq!(
        search("needle"),
        "needle src/needle.rs src/big-needle.rs src/xneedlex needle/other"
    );
    assert_eq!(search("SRC big"), "src/big-needle.rs");
    assert_eq!(search("absent"), "");
    let mut session = super::search::Session::whole(String::new(), scratch.0.clone(), false);
    assert_eq!(session.query("nee").rows.len(), 5);
    assert_eq!(session.query("needle.").rows.len(), 2);
    assert_eq!(session.query("plain").rows.len(), 1);
}

#[test]
fn a_folder_size_counts_every_level() {
    let scratch = Scratch::new();
    for at in 0..30 {
        scratch.file(&format!("d/e{at}/f"), "12345");
    }
    let replies = serve(&[
        list(&scratch.wire("")),
        r#"{"c":"dirsize","rows":[0]}"#.into(),
    ]);
    let sizes = of(&replies, "dirsized");
    // Ending the input cancels a size still being measured, so an answer is optional but never wrong.
    assert!(sizes.iter().all(|size| count(size, "bytes") == 150));
    let sizes = super::sizes::Sizes::default();
    let size = sizes.measure(&scratch.0, sizes.generation()).unwrap();
    assert_eq!((size.bytes, size.partial), (150, false));
    assert_eq!(sizes.cached(&scratch.0), Some(size));
    sizes.forget();
    assert_eq!(sizes.cached(&scratch.0), None);
}

#[test]
fn located_rows_match_the_whole_path() {
    let scratch = Scratch::new();
    scratch.file("a", "");
    scratch.file("b", "");
    let ask = format!(
        r#"{{"c":"locate","id":3,"paths":["{}","{}","/elsewhere/a"]}}"#,
        scratch.wire("b"),
        scratch.wire("gone")
    );
    let replies = serve(&[list(&scratch.wire("")), ask]);
    let matches = of(&replies, "located")[0]
        .get("matches")
        .and_then(Json::as_array)
        .unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(count(&matches[0], "index"), 1);
}

#[test]
fn a_failed_listing_says_so_and_leaves_the_view() {
    let scratch = Scratch::new();
    scratch.file("kept", "");
    let gone = list(&scratch.wire("gone"));
    let replies = serve(&[
        list(&scratch.wire("")),
        gone,
        r#"{"c":"window","start":0,"count":5}"#.into(),
    ]);
    assert_eq!(text(of(&replies, "error")[0], "where"), "list");
    assert_eq!(names(of(&replies, "rows").last().unwrap()), ["kept"]);
}

#[test]
fn a_change_in_the_open_folder_is_announced() {
    let scratch = Scratch::new();
    let (told, changed) = std::sync::mpsc::channel();
    let watch = Os::watch(&scratch.0, move || {
        let _ = told.send(());
    });
    std::thread::sleep(std::time::Duration::from_millis(20));
    scratch.file("new", "");
    changed
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    drop(watch);
}

#[test]
fn a_plugin_id_never_climbs_out_of_the_plugins_folder() {
    for id in ["", ".", "..", "../x", "a/b"] {
        assert!(!Os::valid_leaf(id), "{id:?}");
    }
}
