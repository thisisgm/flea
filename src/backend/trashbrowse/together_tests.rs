// Select all, the size summary and restore read many items per gio call, and still answer for each one.
use super::*;
use crate::backend::{testdir::TestDir, trashdelete::RESTORE_BATCH_ITEMS};
use details::TOGETHER;
use std::path::Path;

fn name(index: usize) -> String {
    format!("item_{index:04}.txt")
}
fn write(path: PathBuf, bytes: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}
fn entries(folder: PathBuf) -> usize {
    std::fs::read_dir(folder).unwrap().count()
}
fn calls(home: &Path, op: &str) -> usize {
    let log = std::fs::read_to_string(home.join("gio-calls")).unwrap();
    log.lines().filter(|line| *line == op).count()
}
fn ask(session: &mut Session, op: &str, fields: &str) -> String {
    session.handle(&format!(
        r#"{{"c":"trashbrowse","op":"{op}","id":1{fields}}}"#
    ))
}
// Runs `test` again in a child whose HOME holds `count` trashed items and whose gio is the fixture, where this answers that HOME and a session that has listed it.
fn trashed(test: &str, count: usize) -> Option<(PathBuf, Session)> {
    let case = format!("{test}:{count}");
    if std::env::var("FLEA_TRASH_TOGETHER").as_ref() != Ok(&case) {
        let d = TestDir::new("trash-together");
        let home = d.join("home");
        write(home.join(".flea-test-sandbox"), "private test HOME\n");
        let bin =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("src/backend/trashbrowse/fixtures/bin");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                &format!("backend::trashbrowse::together_tests::{test}"),
                "--nocapture",
            ])
            .env("FLEA_TRASH_TOGETHER", &case)
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .env("HOME", &home);
        for (key, folder) in [
            ("CACHE_HOME", "cache"),
            ("DATA_HOME", "data"),
            ("CONFIG_HOME", "config"),
            ("STATE_HOME", "state"),
            ("RUNTIME_DIR", "run"),
        ] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
            child.env(format!("XDG_{key}"), home.join(folder));
        }
        let result = child.output().unwrap();
        let said = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && said.contains("running 1 test"),
            "{case}: {said}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return None;
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert!(home.is_absolute() && home.join(".flea-test-sandbox").is_file());
    for index in 0..count {
        write(home.join("data/Trash/files").join(name(index)), "hello\n");
        let original = home.join("original").join(name(index));
        write(
            home.join(format!("data/Trash/info/{}.trashinfo", name(index))),
            &format!(
                "[Trash Info]\nPath={}\nDeletionDate=2026-10-18T09:00:00\n",
                original.display()
            ),
        );
    }
    let mut session = Session {
        scratch: home.join("run"),
        ..Session::default()
    };
    let listed = ask(&mut session, "list", "");
    assert_eq!(field_usize(&listed, "total"), Some(count), "{listed}");
    write(home.join("gio-calls"), "");
    Some((home, session))
}

#[test]
fn select_reads_items_together_in_both_passes() {
    for count in [1, TOGETHER, TOGETHER + 1, 129] {
        let Some((home, mut session)) =
            trashed("select_reads_items_together_in_both_passes", count)
        else {
            continue;
        };
        let reply = ask(&mut session, "select", "");
        assert_eq!(
            field_usize(&reply, "selectionCount"),
            Some(count),
            "{reply}"
        );
        assert_eq!(
            calls(&home, "info"),
            2 * count.div_ceil(TOGETHER),
            "{count} items"
        );
        return;
    }
}

#[test]
fn summary_reads_items_together() {
    for (count, reads) in [(1, 1), (3, 2), (10, 4), (100, 10)] {
        let Some((home, mut session)) = trashed("summary_reads_items_together", count) else {
            continue;
        };
        let reply = ask(&mut session, "summary", "");
        assert_eq!(field_usize(&reply, "bytes"), Some(count * 6), "{reply}");
        assert_eq!(calls(&home, "info"), reads, "{count} items");
        return;
    }
}

#[test]
fn restore_reads_items_together() {
    for (count, reads) in [
        (1, 1),
        (RESTORE_BATCH_ITEMS, 4),
        (RESTORE_BATCH_ITEMS + 1, 5),
    ] {
        let Some((home, mut session)) = trashed("restore_reads_items_together", count) else {
            continue;
        };
        let reply = ask(&mut session, "restore", r#","all":true"#);
        assert_eq!(
            (field_usize(&reply, "done"), field_usize(&reply, "failed")),
            (Some(count), Some(0)),
            "{reply}"
        );
        assert_eq!(calls(&home, "info"), reads, "{count} items");
        assert_eq!(
            (
                entries(home.join("original")),
                entries(home.join("data/Trash/files"))
            ),
            (count, 0)
        );
        return;
    }
}

#[test]
fn an_item_replaced_between_the_two_passes_refuses_the_selection() {
    let Some((home, mut session)) = trashed(
        "an_item_replaced_between_the_two_passes_refuses_the_selection",
        40,
    ) else {
        return;
    };
    // Three calls read the items, two list them again, and the eighth reads the last eight again.
    write(home.join("before-call-8").join(name(39)), "other\n");
    let reply = ask(&mut session, "select", "");
    assert!(
        reply.contains("The Trash selection changed; select the items again."),
        "{reply}"
    );
    assert!(session.selection.is_none());
}

#[test]
fn an_item_replaced_or_gone_before_its_chunk_moves_fails_alone() {
    let Some((home, mut session)) = trashed(
        "an_item_replaced_or_gone_before_its_chunk_moves_fails_alone",
        100,
    ) else {
        return;
    };
    let selected = ask(&mut session, "select", "");
    let token = field_usize(&selected, "selectionToken").unwrap();
    std::fs::remove_file(home.join("data/Trash/files").join(name(3))).unwrap();
    write(home.join("gio-calls"), "");
    // The first 64 take one refused call, its 16 single reads and three more calls; the next call reads item 70.
    write(home.join("before-call-21").join(name(70)), "other\n");
    let reply = ask(
        &mut session,
        "restore",
        &format!(r#","selectionToken":{token}"#),
    );
    assert_eq!(
        (field_usize(&reply, "done"), field_usize(&reply, "failed")),
        (Some(98), Some(2)),
        "{reply}"
    );
    for (index, why) in [
        (3, "The Trash could not be read."),
        (70, "The Trash selection changed; select the items again."),
    ] {
        assert!(!home.join("original").join(name(index)).exists());
        let row = reply
            .split(r#"{"uri""#)
            .find(|row| row.contains(&format!(r#""name":"{}""#, name(index))))
            .unwrap();
        assert!(row.contains(why), "{row}");
    }
    assert_eq!(
        std::fs::read_to_string(home.join("data/Trash/files").join(name(70))).unwrap(),
        "other\n"
    );
}

#[test]
fn summary_stops_slow_single_item_retries_at_deadline() {
    let count = 15;
    let Some((home, mut session)) = trashed(
        "summary_stops_slow_single_item_retries_at_deadline",
        count,
    ) else {
        return;
    };
    // Chunks are 1, 2, 4, 8: fail the 8-item group so retries run one by one at 750 ms each.
    write(home.join("fail-info-group"), "8\n");
    write(home.join("slow-retry-ms"), "750\n");
    let reply = ask(&mut session, "summary", "");
    assert!(reply.contains(r#""partial":true"#), "{reply}");
    let bytes = field_usize(&reply, "bytes").unwrap();
    assert!(bytes < count * 6, "expected partial bytes, got {reply}");
    let reads = calls(&home, "info");
    assert!(
        (4..=7).contains(&reads),
        "expected deadline stop before all 8 retries ran, got {reads} info calls ({reply})"
    );
}
