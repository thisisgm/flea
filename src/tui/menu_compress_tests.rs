use super::*;

fn request(w: &mut Wire, paths: &[&str], format: &str) -> Json {
    let mut m = opened(w, false);
    select(&mut m, "compress");
    press(&mut m, Key::named("Return", ""), w);
    press(&mut m, Key::named("Return", ""), w);
    drain(w);
    let reply = Json::Obj(vec![
        ("t".into(), word("menuaction")),
        ("op".into(), word("activate")),
        ("id".into(), number(m.action_id)),
        ("ok".into(), Json::Bool(true)),
        ("action".into(), word(&format!("compress:{format}"))),
        ("paths".into(), Json::Arr(paths.iter().map(|path| word(path)).collect())),
    ]);
    m.receive(reply, w).unwrap();
    sent(&drain(w), "archive", "compress")[0].clone()
}

#[test]
fn tui_compress_selection_parent() {
    let (mut w, reader) = wire::echo_wire();
    let one = "/fx/v/work/a/b/one.txt";
    let two = "/fx/v/work/a/b/two.txt";
    let single = request(&mut w, &[one], "zip");
    let multiple = request(&mut w, &[one, two], "zip");
    let raw = "/fx/v/work/a/b\u{fffd}\u{0}62ff";
    let raw_one = format!("{raw}/one\u{fffd}.txt\u{0}6f6e65ff2e747874");
    let raw_two = format!("{raw}/two.txt");
    let raw_single = request(&mut w, &[&raw_one], "zip");
    let raw_multiple = request(&mut w, &[&raw_one, &raw_two], "zip");
    wire::finish(w, reader);
    assert_eq!(
        [
            text(&single, "dest"),
            text(&multiple, "dest"),
            text(&raw_single, "dest"),
            text(&raw_multiple, "dest"),
        ],
        [
            "/fx/v/work/a/b/one.zip",
            "/fx/v/work/a/b/b.zip",
            "/fx/v/work/a/b\u{fffd}\u{0}62ff/one\u{fffd}.zip\u{0}6f6e65ff2e7a6970",
            "/fx/v/work/a/b\u{fffd}\u{0}62ff/b\u{fffd}.zip\u{0}62ff2e7a6970",
        ]
    );
}

#[test]
fn backend_compress_selection_parent() {
    use crate::backend::{
        archive::Formats,
        archivereq::{archive_line, ArchiveRequest},
        testdir::TestDir,
    };
    use std::sync::{atomic::AtomicBool, Arc};

    let dir = TestDir::new("compress-selection-parent");
    let parent = dir.dir("root/sub/deep");
    let one = dir.file("root/sub/deep/one.txt", "one");
    let two = dir.file("root/sub/deep/two.txt", "two");
    let (mut w, reader) = wire::echo_wire();
    let mut m = model();
    m.path = dir.join("root");
    m.menu_view.folder = m.path.clone();
    m.menu_action = "compress".into();
    m.receive(Json::Obj(vec![
        ("t".into(), word("menuaction")),
        ("op".into(), word("activate")),
        ("id".into(), number(m.action_id)),
        ("ok".into(), Json::Bool(true)),
        ("action".into(), word("compress:tar")),
        ("paths".into(), Json::Arr(vec![word(&one.exact_text()), word(&two.exact_text())])),
    ]), &mut w).unwrap();
    let values = drain(&mut w);
    let sent = sent(&values, "archive", "compress")[0];
    wire::finish(w, reader);
    let dest = flea::bytename::exact(text(sent, "dest"));
    let expected = parent.join("deep.tar");
    assert_eq!(dest, expected);

    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let formats = Formats::probe();
    if !formats.offers("tar") {
        return;
    }

    let request = ArchiveRequest {
        compressing: true,
        paths: sent.get("paths").and_then(Json::as_array).unwrap()
            .iter().map(|path| path.as_str().unwrap().to_owned()).collect(),
        format: text(sent, "format").into(),
        archive: Default::default(),
        dest,
        password: String::new(),
        encrypt_names: false,
    };
    let line = archive_line(1, request, &formats, None, Arc::new(AtomicBool::new(false)), None);
    assert!(line.contains(r#""ok":true"#), "{line}");
    assert!(
        expected.is_file() && !dir.join("root/root.tar").exists(),
        "expected deep.tar beside the sources, got {}",
        text(sent, "dest")
    );
}
