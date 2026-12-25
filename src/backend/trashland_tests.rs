use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::trash::Entry as TrashEntry;
use crate::jsondoc::{self, Json};
use flea::backend_lines::{Lines, MAX_LINE_BYTES};

fn land_in(out: &mut Vec<u8>, ops: &mut Ops, message: OpMsg) {
    super::super::renamework::test_request(out, ops, |out, ops| {
        super::land(out, ops, message);
        Vec::new()
    });
}

fn trashed_step(path: PathBuf) -> Step {
    Step::Trashed(TrashEntry {
        original: path,
        uri: String::new(),
        before: Vec::new(),
        trashed_at: String::new(),
        folder: None,
    })
}

fn parse_moved(line: &str) -> Vec<String> {
    let doc = jsondoc::parse(line).expect("valid trashed json");
    doc.get("moved")
        .and_then(Json::as_array)
        .expect("moved array")
        .iter()
        .filter_map(Json::as_str)
        .map(String::from)
        .collect()
}

#[test]
fn trashed_reply_keeps_one_moved_anchor_per_parent_folder() {
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut ops = Ops::new(tx);
    let (id, _) = ops.claim_transfer();
    let mut steps = Vec::new();
    for i in 0..10 {
        steps.push(trashed_step(PathBuf::from(format!(
            "/dir_a/file_{i:02}.txt"
        ))));
    }
    for i in 0..5 {
        steps.push(trashed_step(PathBuf::from(format!(
            "/dir_b/file_{i:02}.txt"
        ))));
    }
    let entry = Entry {
        op: "trash".to_string(),
        steps,
    };
    let mut buf = Vec::new();
    land_in(
        &mut buf,
        &mut ops,
        OpMsg::Trashed {
            id,
            request: 7,
            ok: 15,
            failed: 0,
            entry,
            reason: String::new(),
            announced: false,
        },
    );
    let line = String::from_utf8(buf).expect("utf8");
    let moved = parse_moved(line.trim());
    assert_eq!(moved, vec!["/dir_a/file_00.txt", "/dir_b/file_00.txt"]);
}

#[test]
fn trashed_reply_for_100k_files_in_one_folder_fits_well_under_line_limit() {
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut ops = Ops::new(tx);
    let (id, _) = ops.claim_transfer();
    let pad = "p".repeat(145);
    let mut steps = Vec::with_capacity(100_000);
    for i in 0..100_000 {
        steps.push(trashed_step(PathBuf::from(format!(
            "/{pad}/file_{i:06}.txt"
        ))));
    }
    let entry = Entry {
        op: "trash".to_string(),
        steps,
    };
    let mut buf = Vec::new();
    land_in(
        &mut buf,
        &mut ops,
        OpMsg::Trashed {
            id,
            request: 9,
            ok: 100_000,
            failed: 0,
            entry,
            reason: String::new(),
            announced: false,
        },
    );
    assert!(
        buf.len() < 1024,
        "single-folder 100k trashed reply must stay tiny, got {} bytes",
        buf.len()
    );
    let mut lines = Lines::default();
    let mut received = Vec::new();
    lines.push(&buf, true, |line| received.push(line.map(<[u8]>::to_vec)));
    assert_eq!(received.len(), 1);
    let raw = received[0]
        .as_ref()
        .expect("Lines must accept trashed reply");
    assert!(raw.len() < MAX_LINE_BYTES);
    let text = std::str::from_utf8(raw).expect("utf8");
    assert_eq!(parse_moved(text), vec![format!("/{pad}/file_000000.txt")]);
}

#[test]
fn trashed_partial_refusal_anchors_first_moved_item_and_stays_compact() {
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut ops = Ops::new(tx);
    let (id, _) = ops.claim_transfer();
    let steps = (1..=50)
        .map(|i| trashed_step(PathBuf::from(format!("/dir_a/moved_{i:02}.txt"))))
        .collect();
    let entry = Entry {
        op: "trash".to_string(),
        steps,
    };
    let mut buf = Vec::new();
    land_in(
        &mut buf,
        &mut ops,
        OpMsg::Trashed {
            id,
            request: 11,
            ok: 50,
            failed: 3,
            entry,
            reason: "permission denied".to_string(),
            announced: false,
        },
    );
    let line = String::from_utf8(buf).expect("utf8");
    let doc = jsondoc::parse(line.trim()).expect("valid json");
    assert_eq!(doc.get("ok").and_then(Json::as_f64), Some(50.0));
    assert_eq!(doc.get("failed").and_then(Json::as_f64), Some(3.0));
    assert_eq!(
        doc.get("err").and_then(Json::as_str),
        Some("permission denied")
    );
    assert_eq!(parse_moved(line.trim()), vec!["/dir_a/moved_01.txt"]);
}

#[test]
fn items_left_on_a_read_only_drive_say_so_instead_of_gios_words() {
    let d = TestDir::new("trashland-read-only");
    let (locked, other) = (d.file("locked.bin", "x"), d.file("other.bin", "y"));
    let gio = "gio: file:///x: Unable to find or create trash directory";
    let mount = |options: &str| format!("36 1 7:3 / {} {options} - ext4 /dev/loop3 {options}\n", d.path().display());
    let paths = vec![locked.clone(), other.clone()];
    let _held = crate::backend::iomount::test_hold_body(mount("ro,nosuid"));
    assert_eq!(read_only_reason(&paths, &[], 2, gio), "the drive is read-only");
    assert_eq!(read_only_reason(&paths, std::slice::from_ref(&other), 1, gio), "the drive is read-only", "only the item left behind is judged");
    assert_eq!(read_only_reason(&paths, &paths, 0, ""), "", "nothing failed, so nothing is said");
    drop(_held);
    let _held = crate::backend::iomount::test_hold_body(mount("rw,nosuid"));
    assert_eq!(read_only_reason(&paths, &[], 2, gio), gio, "a writable drive keeps gio's own reason");
}
