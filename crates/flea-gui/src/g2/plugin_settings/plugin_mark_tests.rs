//! No installed plugin is left without a mark, whatever its manifest names.
use super::choice_tests::opened_from;
use super::page_tests::checksums;
use gpui::{Hsla, TestAppContext};
use std::fs::{DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::time::{SystemTime, UNIX_EPOCH};

#[gpui::test]
fn a_plugin_with_no_drawable_mark_wears_the_plug(cx: &mut TestAppContext) {
    let packaging = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packaging")
        .canonicalize()
        .unwrap();
    let real = packaging.join("com.thisisgm.flea.svg");
    let real = real.to_str().unwrap();
    let gone = packaging.join("no-such-mark.svg");
    let gone = gone.to_str().unwrap();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("flea-bad-mark-{}-{stamp}", std::process::id()));
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let scratch = dir.join("bad-mark.svg");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&scratch)
        .unwrap()
        .write_all(b"<svg broken")
        .unwrap();
    let bad = scratch.canonicalize().unwrap();
    let bad_path = bad.to_str().unwrap();
    let own = format!("flea-st2-mark:{real}");
    let hash = super::glyphs::glyph("hash").unwrap().0;
    let plug = super::glyphs::glyph("plug").unwrap().0;
    for (glyph, path, key) in [
        ("hash", "", hash.as_ref()),
        ("hash", gone, hash.as_ref()),
        ("hash", bad_path, hash.as_ref()),
        ("hash", real, own.as_str()),
        ("", "", plug.as_ref()),
        ("no-such-glyph", "", plug.as_ref()),
        ("", gone, plug.as_ref()),
        ("", bad_path, plug.as_ref()),
        ("", real, own.as_str()),
    ] {
        let mut plugin = checksums(true, None);
        plugin.manifest.glyph = glyph.into();
        plugin.mark_path = path.into();
        let (pane, _, cx) = opened_from(cx, plugin, 462., 656.);
        pane.read_with(&cx, |pane, _| {
            let mark = pane.head_mark(16., Hsla::default()).unwrap();
            assert_eq!(mark.key(), key, "{glyph:?} with {path:?}");
        });
    }
    let _ = std::fs::remove_file(&bad);
    let _ = std::fs::remove_dir(&dir);
}
