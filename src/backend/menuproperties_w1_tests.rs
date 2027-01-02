// Wave 1 deterministic regression tests for symlink/media safety, FIFO non-blocking, non-UTF-8 targets, and structured multi-select replies.
use super::*;
use crate::backend::fifotest::{mkfifo, within};
use crate::backend::regfile::count_opens;
use crate::backend::testdir::TestDir;
use crate::backend::{extclass, iomount};
use crate::json::{field_bool, field_str};
use std::ffi::OsStr;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;

// Minimal valid 1x1 PNG (67 bytes) for verified image dimension probing without EXIF.
const ONE_BY_ONE_PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, b'I', b'D', b'A', b'T', 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xdd, 0x8d, 0xb0, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N',
    b'D', 0xae, 0x42, 0x60, 0x82,
];

fn single_fields(path: &Path) -> String {
    let item = Selected::inspect(path.to_str().unwrap()).unwrap();
    let meta = item.current().unwrap();
    single(&item, &meta, &Cancellation::default().next()).unwrap()
}

#[test]
fn gate5_symlink_into_autofs_leaves_target_existence_unknown() {
    let sandbox = TestDir::new("properties-autofs-link");
    let mount = sandbox.dir("auto");
    let target = sandbox.file("auto/movie", "fixture");
    let link = sandbox.join("movie");
    symlink(target, &link).unwrap();
    let _body = iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - autofs systemd-1 rw\n",
        mount.display()
    ));
    extclass::test_reset_link_reads();
    let fields = single_fields(&link);
    assert!(fields.contains(r#""targetExists":null"#), "{fields}");
    assert!(extclass::test_link_reads()
        .iter()
        .all(|p| !p.starts_with(&mount)));
}

#[test]
fn gate5_symlink_chain_into_nfs_leaves_target_existence_unknown() {
    let sandbox = TestDir::new("properties-nfs-link-chain");
    let mount = sandbox.dir("nas");
    let target = sandbox.file("nas/movie", "fixture");
    let first = sandbox.join("first");
    let second = sandbox.join("second");
    symlink("second", &first).unwrap();
    symlink(target, &second).unwrap();
    let _body = iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs n:/s rw\n",
        mount.display()
    ));
    extclass::test_reset_link_reads();
    let fields = single_fields(&first);
    assert!(fields.contains(r#""targetExists":null"#), "{fields}");
    let reads = extclass::test_link_reads();
    assert!(reads.contains(&second));
    assert!(reads.iter().all(|p| !p.starts_with(&mount)));
}

#[test]
fn gate5_dxf_drawing_has_no_photo_facts() {
    let sandbox = TestDir::new("properties-dxf");
    let drawing = sandbox.file("drawing.dxf", "0\nSECTION\n2\nENTITIES\n");
    let fields = single_fields(&drawing);
    assert!(fields.contains(r#""photo":null"#), "{fields}");
}

#[test]
fn gate5_symlink_into_gvfs_and_symlink_loop_leave_existence_unknown() {
    let sandbox = TestDir::new("properties-link-unknown");
    let bridge = sandbox.dir("gvfs");
    let share = sandbox.dir("gvfs/sftp:host=a");
    let file = sandbox.file("gvfs/sftp:host=a/movie", "fixture");
    let gvfs = sandbox.join("movie");
    symlink(file, &gvfs).unwrap();
    crate::backend::gvfsroot::with_test_bridge(bridge.to_str().unwrap(), || {
        extclass::test_reset_link_reads();
        let fields = single_fields(&gvfs);
        assert!(fields.contains(r#""targetExists":null"#), "{fields}");
        assert!(extclass::test_link_reads()
            .iter()
            .all(|p| !p.starts_with(&share)));
    });

    let looped = sandbox.join("loop");
    symlink("loop", &looped).unwrap();
    let fields = single_fields(&looped);
    assert!(fields.contains(r#""targetExists":null"#), "{fields}");
}

#[test]
fn gate5_symlink_through_procfs_leaves_target_existence_unknown() {
    let sandbox = TestDir::new("properties-procfs-link");
    let target = sandbox.file("target", "fixture");
    let live = sandbox.join("live");
    let broken = sandbox.join("broken");
    symlink(&target, &live).unwrap();
    symlink("missing", &broken).unwrap();
    assert_eq!(extclass::local_target_exists(&live), Some(true));
    assert_eq!(extclass::local_target_exists(&broken), Some(false));

    let file = std::fs::File::open(&target).unwrap();
    sandbox.assert_contains(&target);
    std::fs::remove_file(&target).unwrap();
    let link = sandbox.join("proc-fd");
    symlink(format!("/proc/self/fd/{}", file.as_raw_fd()), &link).unwrap();
    assert!(std::fs::metadata(&link).is_ok());

    extclass::test_reset_link_reads();
    assert_eq!(extclass::local_target_exists(&link), None);
    assert!(extclass::test_link_reads()
        .iter()
        .all(|path| !path.starts_with("/proc")));
}

#[test]
fn gate5_local_symlink_requires_a_directory_before_slash_dot_or_parent() {
    let sandbox = TestDir::new("properties-local-link-path");
    sandbox.file("file", "fixture");
    sandbox.dir("dir");
    for (name, target, expected) in [
        ("file-slash", "file/", "false"),
        ("file-dot", "file/.", "false"),
        ("file-parent", "file/../dir", "false"),
        ("dir-slash", "dir/", "true"),
    ] {
        let link = sandbox.join(name);
        symlink(target, &link).unwrap();
        let fields = single_fields(&link);
        assert!(
            fields.contains(&format!(r#""targetExists":{expected}"#)),
            "{fields}"
        );
    }
}

#[test]
fn gate5_symlink_photo_does_zero_opens_and_broken_vs_valid_vs_remote_target_exists() {
    let sandbox = TestDir::new("w1-symlink-safety");
    let real_img = sandbox.join("real.png");
    std::fs::write(&real_img, ONE_BY_ONE_PNG).unwrap();
    let link_photo = sandbox.join("photo.jpg");
    symlink(&real_img, &link_photo).unwrap();

    let item = Selected::inspect(link_photo.to_str().unwrap()).unwrap();
    let meta = item.current().unwrap();
    let cancel = Cancellation::default().next();
    let (res, opens) = count_opens(|| single(&item, &meta, &cancel));
    let fields = res.unwrap();
    assert_eq!(
        opens, 0,
        "symlink named photo.jpg must perform 0 content opens"
    );
    assert!(fields.contains(r#""photo":null"#), "{fields}");
    assert!(fields.contains(r#""targetExists":true"#), "{fields}");

    // Dangling local symlink -> confirmed missing target (targetExists: false), card succeeds.
    let broken = sandbox.join("broken.link");
    symlink(sandbox.join("does-not-exist"), &broken).unwrap();
    let bitem = Selected::inspect(broken.to_str().unwrap()).unwrap();
    let bmeta = bitem.current().unwrap();
    let bfields = single(&bitem, &bmeta, &cancel).unwrap();
    assert!(bfields.contains(r#""targetExists":false"#), "{bfields}");
    assert!(bfields.contains(r#""targetUnreadable":false"#), "{bfields}");

    // Remote mount symlink -> targetExists is null (never blocks on remote mount).
    let remote_dir = sandbox.dir("remote_mnt");
    let remote_link = remote_dir.join("rlink");
    symlink(sandbox.join("does-not-exist"), &remote_link).unwrap();
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs n:/s rw\n",
        remote_dir.display()
    );
    let _body = crate::backend::iomount::test_hold_body(body);
    let ritem = Selected::inspect(remote_link.to_str().unwrap()).unwrap();
    let rmeta = ritem.current().unwrap();
    let rfields = single(&ritem, &rmeta, &cancel).unwrap();
    assert!(rfields.contains(r#""targetExists":null"#), "{rfields}");
}

#[test]
fn gate5_regular_image_reads_verified_dimensions_and_fifo_never_blocks() {
    let sandbox = TestDir::new("w1-reg-and-fifo");
    let png = sandbox.join("pixel.png");
    std::fs::write(&png, ONE_BY_ONE_PNG).unwrap();
    let item = Selected::inspect(png.to_str().unwrap()).unwrap();
    let meta = item.current().unwrap();
    let cancel = Cancellation::default().next();
    let (res, opens) = count_opens(|| single(&item, &meta, &cancel));
    assert!(
        opens > 0,
        "positive control: verified regular PNG probe must be observed by count_opens"
    );
    let fields = res.unwrap();
    assert!(
        fields.contains(r#""w":1,"h":1"#),
        "verified regular PNG must expose dimensions: {fields}"
    );

    // Mismatched (dev, ino) refuses verified photo read (TOCTOU guard).
    let wrong = crate::backend::metareq::photo_verified(
        &png,
        (meta.dev(), meta.ino().wrapping_add(1)),
        true,
    );
    assert_eq!(wrong.width, None);

    // FIFO named photo.jpg never blocks and performs 0 content probes.
    let fifo = sandbox.join("photo.jpg");
    mkfifo(&fifo);
    let fitem = Selected::inspect(fifo.to_str().unwrap()).unwrap();
    let fmeta = fitem.current().unwrap();
    let (fres, fopens) = within("menuproperties_fifo", move || {
        count_opens(|| single(&fitem, &fmeta, &Cancellation::default().next()))
    });
    assert_eq!(fopens, 0);
    let ffields = fres.unwrap();
    assert!(ffields.contains(r#""kind":"Special file""#));
    assert!(ffields.contains(r#""photo":null"#));
}

#[test]
fn gate5_non_utf8_target_spelling_and_structured_multi_select_fields() {
    let sandbox = TestDir::new("w1-exact-and-multi");
    let raw_target = PathBuf::from(OsStr::from_bytes(b"/tmp/col\xff/leaf"));
    let link = sandbox.join("exact.link");
    symlink(&raw_target, &link).unwrap();
    let item = Selected::inspect(link.to_str().unwrap()).unwrap();
    let meta = item.current().unwrap();
    let cancel = Cancellation::default().next();
    let fields = single(&item, &meta, &cancel).unwrap();
    let wrapped = format!("{{{fields}}}");
    let doc = flea::jsondoc::parse(&wrapped).unwrap();
    let target = doc.get("target").and_then(|v| v.as_str()).unwrap();
    assert!(
        flea::bytename::is_exact(target),
        "raw non-UTF-8 link target must keep exact transport encoding: {target:?}"
    );
    assert_eq!(flea::bytename::display(target), "/tmp/col\u{fffd}/leaf");

    // Multi-select emits structured kindCounts, epochs, and shared parent.
    let a = sandbox.file("a.jpg", "abc");
    let b = sandbox.dir("sub");
    let selected = [
        Selected::inspect(a.to_str().unwrap()).unwrap(),
        Selected::inspect(b.to_str().unwrap()).unwrap(),
    ];
    let (tx, rx) = channel();
    assert!(serve(
        r#"{"op":"properties","id":7}"#,
        7,
        &selected,
        &tx,
        &cancel
    ));
    let mut last = String::new();
    while let Ok(OpMsg::Meta { line }) = rx.try_recv() {
        last = line;
    }
    assert!(field_bool(&last, "ok") && field_bool(&last, "done"));
    assert!(
        last.contains(r#""kindCounts":{"folder":1,"image":1}"#),
        "{last}"
    );
    assert_eq!(
        field_str(&last, "parent").as_deref(),
        Some(sandbox.path().to_str().unwrap())
    );
    assert!(last.contains(r#""newestEpoch":"#) && last.contains(r#""oldestEpoch":"#));

    // Checked sum overflow refuses cleanly.
    assert_eq!(
        add_bytes(u64::MAX, 1).unwrap_err(),
        "The selected items are too large to total."
    );
}
