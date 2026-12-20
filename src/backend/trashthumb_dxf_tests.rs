use super::{fixture, request, request_line, TestDir, Thumbnailers};
use crate::backend::{aliases::Aliases, mime::Db};
use std::sync::Arc;

#[test]
fn trash_queue_uses_native_dxf_mime_over_a_conflicting_glob() {
    let d = TestDir::new("trash-thumb-dxf");
    let (mut tb, mut st, pool, cache, _, _, _) = fixture(&d);
    tb.mime = Arc::new(Db::from_str("50:application/vnd.dxf:*.dxf\n")).into();
    tb.aliases = Arc::new(Aliases::from_str("")).into();
    let spec = "[Thumbnailer Entry]\nExec=/usr/bin/false %i %o %s\nMimeType=application/vnd.dxf;\n";
    tb.thumbs = Arc::new(Thumbnailers::from_entries(
        &[("dxf.thumbnailer".into(), spec.into())],
        &tb.aliases,
    ))
    .into();
    assert_eq!(tb.mime.lookup("drawing.dxf"), Some("application/vnd.dxf"));
    assert!(tb.thumbs.for_mime("application/vnd.dxf", &tb.aliases).is_some());

    let path = d.file("files/drawing (1).dxf", "0\nSECTION\n2\nENTITIES\n");
    d.file("info/drawing (1).dxf.trashinfo", "[Trash Info]\nPath=/original/drawing.dxf\n");
    let line = request_line(&path, 1).replace("/original/photo.jpg", "/original/drawing.dxf");
    let mut out = Vec::new();
    request(&mut out, &mut st, &tb, &pool, &cache, &line);
    assert!(out.is_empty());
    let jobs = pool.cancel_all();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].path, path);
    assert_eq!(jobs[0].mime, "image/vnd.dxf");
}
