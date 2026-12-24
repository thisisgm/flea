//! The class on a listed line, the first window's kept stats and which windows start the video worker early.
use super::*;
use crate::backend::run::thumbwarm::wanted;

fn folder(tag: &str, names: &[String]) -> Loop {
    let mut l = Loop::new(tag);
    l.pool = Pool::idle();
    // An entry counts only when its program exists, so the shipped command line names a stand-in.
    let program = l.dir.join("ffmpegthumbnailer");
    flea::executable_file::write(&program, b"#!/bin/sh\nexit 1\n", 0o700).unwrap();
    let text = format!(
        "[Thumbnailer Entry]\nExec={} -i %i -o %o -s %s -f\nMimeType=video/mp4;\n",
        program.display()
    );
    let entry = ("v.thumbnailer".to_string(), text);
    l.tb.thumbs = Arc::new(Thumbnailers::from_entries(&[entry], &l.tb.aliases)).into();
    l.dir.dir("films");
    for name in names {
        l.dir.file(&format!("films/{name}"), "never decoded");
    }
    l
}

// Lists the folder through the real parser and dispatch, waiting for the scan thread a remote folder takes.
fn listed(l: &mut Loop) -> String {
    let films = l.dir.join("films");
    let line = list(&films).replace(r#""first":10"#, r#""first":100"#);
    assert!(l.request(&line) == Control::Continue);
    if l.out.is_empty() {
        let done = l.wait(is_list);
        l.feed(done);
    }
    l.said()
}

fn class(said: &str) -> Option<String> {
    let line = said.lines().find(|line| line.contains(r#""t":"listed""#));
    let line = crate::jsondoc::parse(line.expect("a listed line")).unwrap();
    let class = line.get("class").and_then(crate::jsondoc::Json::as_str);
    class.map(str::to_owned)
}

#[test]
fn a_local_video_in_the_first_window_starts_the_worker() {
    let mut l = folder("warm-local", &["clip.mp4".into(), "note.txt".into()]);
    assert!(!wanted(&l.st, &l.tb, &l.cache), "nothing is listed yet");
    assert_eq!(class(&listed(&mut l)).as_deref(), Some(""));
    assert_eq!(
        l.st.window_meta.len(),
        2,
        "the first window's stats are kept"
    );
    assert!(wanted(&l.st, &l.tb, &l.cache));
    assert!(l.request(r#"{"c":"thumbwarm"}"#) == Control::Continue);
    assert!(l.said().is_empty(), "the command has no answer");
}

#[test]
fn a_folder_without_a_near_video_starts_no_worker() {
    let mut text = folder("warm-text", &["note.txt".into()]);
    listed(&mut text);
    assert!(!wanted(&text.st, &text.tb, &text.cache));
    let mut names: Vec<String> = (0..80).map(|row| format!("a{row:02}.txt")).collect();
    names.push("z.mp4".into());
    let mut far = folder("warm-far", &names);
    listed(&mut far);
    assert_eq!(far.st.window_meta.len(), names.len());
    assert!(!wanted(&far.st, &far.tb, &far.cache));
}

#[test]
fn a_network_folder_names_its_class_and_starts_no_worker() {
    let mut l = folder("warm-remote", &["clip.mp4".into()]);
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    assert_eq!(class(&listed(&mut l)).as_deref(), Some("network"));
    assert!(!wanted(&l.st, &l.tb, &l.cache));
}
