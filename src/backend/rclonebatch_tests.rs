use super::*;
use crate::backend::jobwork::capture;

fn make_batch_items(paths: &[PathBuf]) -> Vec<BatchItem> {
    paths
        .iter()
        .map(|p| {
            let text = p.to_string_lossy().into_owned();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            BatchItem {
                path: text.clone(),
                name,
                selected: capture(std::slice::from_ref(&text)),
                size: 2,
            }
        })
        .collect()
}

#[test]
fn rclone_batch_ignores_unselected_sibling_skips_and_fails_selected_skip() {
    let dir = crate::backend::testdir::TestDir::new("rclonesibskip");
    let p1 = dir.file("good.txt", "ok");
    let p2 = dir.file("bad.txt", "no");
    let paths = [p1, p2];

    let mut sibling_log = Log::per_file();
    sibling_log.line(r#"{"level":"notice","object":"other-link","msg":"Can't follow symlink without -L/--copy-links"}"#);
    sibling_log.line(r#"{"level":"notice","object":"other-fifo","msg":"Can't transfer non file/directory"}"#);
    sibling_log.line(r#"{"level":"notice","msg":"2 matching files"}"#);

    let mut failed = Vec::new();
    let mut errors = Vec::new();
    let copied = resolve_copy(
        true,
        &sibling_log,
        make_batch_items(&paths),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(copied.len(), 2);
    assert!(failed.is_empty() && errors.is_empty(), "{failed:?} {errors:?}");

    resolve_check(
        true,
        &sibling_log,
        make_batch_items(&paths),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert!(failed.is_empty() && errors.is_empty(), "{failed:?} {errors:?}");

    // Network failure alongside an unselected sibling skip must report the network error, not the sibling.
    let mut net_log = Log::per_file();
    net_log.line(r#"{"level":"notice","object":"other-link","msg":"Can't follow symlink without -L/--copy-links"}"#);
    net_log.line(r#"{"level":"notice","msg":"Failed to copy: connection reset"}"#);
    resolve_copy(
        false,
        &net_log,
        make_batch_items(&paths),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(failed.len(), 2);
    assert!(
        errors[0].contains("connection reset") && !errors[0].contains("other-link"),
        "{errors:?}"
    );

    // A selected file skipped by rclone still fails by name while its sibling succeeds.
    let mut sel_log = Log::per_file();
    sel_log.line(r#"{"level":"notice","object":"bad.txt","msg":"Can't follow symlink without -L/--copy-links"}"#);
    sel_log.line(r#"{"level":"notice","msg":"1 matching files"}"#);
    failed.clear();
    errors.clear();
    let copied = resolve_copy(
        true,
        &sel_log,
        make_batch_items(&paths),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].name, "good.txt");
    assert_eq!(failed.len(), 1);
    assert!(failed[0].0.ends_with("bad.txt"));
    assert!(errors[0].contains("rclone skipped bad.txt"), "{errors:?}");

    failed.clear();
    errors.clear();
    resolve_check(
        true,
        &sel_log,
        make_batch_items(&paths),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(failed.len(), 1);
    assert!(failed[0].0.ends_with("bad.txt"));
    assert!(errors[0].contains("rclone skipped bad.txt"), "{errors:?}");
}

#[test]
fn rclone_batch_check_fails_closed_on_missing_count_and_partial_vanish() {
    let dir = crate::backend::testdir::TestDir::new("rcloneclosed");
    let p1 = dir.file("a.txt", "1");
    let p2 = dir.file("b.txt", "2");
    let p3 = dir.file("c.txt", "3");

    // Missing "N matching files" row (0 matched) must fail closed, never report checked.
    let empty_log = Log::per_file();
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    resolve_check(
        true,
        &empty_log,
        make_batch_items(&[p1.clone(), p2.clone()]),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(failed.len(), 2);
    assert_eq!(errors, ["a.txt did not match on gdrive."]);

    // When c.txt vanishes and only 1 of 2 remaining files matched, still_present must also fail.
    let items = make_batch_items(&[p1.clone(), p2.clone(), p3.clone()]);
    std::fs::remove_file(&p3).unwrap();
    let mut short_log = Log::per_file();
    short_log.line(r#"{"level":"notice","msg":"1 matching files"}"#);
    failed.clear();
    errors.clear();
    resolve_check(true, &short_log, items, "gdrive", &mut failed, &mut errors);
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert_eq!(errors.len(), 2, "{errors:?}");

    // When c.txt vanishes and both remaining files matched, only c.txt fails.
    std::fs::write(&p3, "3").unwrap();
    let items = make_batch_items(&[p1, p2, p3.clone()]);
    std::fs::remove_file(&p3).unwrap();
    let mut exact_log = Log::per_file();
    exact_log.line(r#"{"level":"notice","msg":"2 matching files"}"#);
    failed.clear();
    errors.clear();
    resolve_check(true, &exact_log, items, "gdrive", &mut failed, &mut errors);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].0.ends_with("c.txt"));
}

#[test]
fn rclone_batch_check_fails_uncompared_files_alongside_named_mismatch() {
    let dir = crate::backend::testdir::TestDir::new("rcloneuncompared");
    let p1 = dir.file("ok.txt", "1");
    let p2 = dir.file("bad.txt", "2");
    let p3 = dir.file("dropped.txt", "3");
    let paths = [p1, p2, p3];

    // 3 files sent, 1 named mismatch + 1 matching = 2 accounted -> unaccounted files must fail too.
    let mut short_log = Log::per_file();
    short_log.line(r#"{"level":"error","object":"bad.txt","msg":"md5 differ"}"#);
    short_log.line(r#"{"level":"notice","msg":"1 matching files"}"#);
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    resolve_check(
        false,
        &short_log,
        make_batch_items(&paths),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(failed.len(), 3, "{failed:?}");
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].contains("bad.txt: md5 differ"));

    // 3 files sent, 1 named mismatch + 2 matching = 3 accounted -> only bad.txt fails.
    let mut full_log = Log::per_file();
    full_log.line(r#"{"level":"error","object":"bad.txt","msg":"md5 differ"}"#);
    full_log.line(r#"{"level":"notice","msg":"2 matching files"}"#);
    failed.clear();
    errors.clear();
    resolve_check(
        false,
        &full_log,
        make_batch_items(&paths),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].0.ends_with("bad.txt"));
    assert_eq!(errors.len(), 1);
}

#[test]
fn rclone_batch_routes_respelled_non_nfc_and_colliding_names_to_single() {
    for unsafe_name in [
        "Icon\u{240d}",
        "pic\u{2401}.txt",
        "pic\u{241f}.txt",
        "del\u{2421}.txt",
        "quote\u{201b}.txt",
        "full\u{ff0e}dot.txt",
        "full\u{ff0f}slash.txt",
        "cafe\u{0301}.txt",
    ] {
        assert_eq!(list_safe_name(OsStr::new(unsafe_name)), None, "{unsafe_name:?}");
    }
    assert_eq!(list_safe_name(OsStr::new("caf\u{00e9}.txt")), Some("caf\u{00e9}.txt"));

    let dir = crate::backend::testdir::TestDir::new("rcloneunicode");
    let nfc = dir.file("caf\u{00e9}.txt", "nfc");
    let nfd = dir.file("cafe\u{0301}.txt", "nfd");
    let upper = dir.file("Report.txt", "U");
    let lower = dir.file("report.txt", "l");
    let respelled = dir.file("Icon\u{240d}", "mac");
    let a = dir.file("alpha.txt", "a");
    let b = dir.file("beta.txt", "b");
    let paths: Vec<String> = [&nfc, &nfd, &upper, &lower, &respelled, &a, &b]
        .iter()
        .map(|p| p.exact_text().into_owned())
        .collect();
    let items: Vec<_> = paths.iter().map(|p| Selected::inspect(p).unwrap()).collect();
    let units = plan(&paths, &items);
    assert_eq!(units.len(), 6);
    for unit in &units[..5] {
        assert!(matches!(unit, Unit::Single { .. }));
    }
    assert!(matches!(&units[5], Unit::Batch { items, .. } if items.len() == 2));

    // Duplicate-in-source notice fails only the named file and multi-thread copy counts as copied.
    let mut dup_log = Log::per_file();
    dup_log.line(r#"{"level":"info","object":"alpha.txt","msg":"Multi-thread Copied (new)"}"#);
    dup_log.line(r#"{"level":"notice","object":"beta.txt","msg":"Duplicate file found in source - ignoring"}"#);
    dup_log.line(r#"{"level":"notice","msg":"1 matching files"}"#);
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    let copied = resolve_copy(
        true,
        &dup_log,
        make_batch_items(&[a.clone(), b.clone()]),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].name, "alpha.txt");
    assert_eq!(failed.len(), 1);
    assert!(failed[0].0.ends_with("beta.txt"));
    failed.clear();
    errors.clear();
    resolve_check(
        true,
        &dup_log,
        make_batch_items(&[a, b]),
        "gdrive",
        &mut failed,
        &mut errors,
    );
    assert_eq!(failed.len(), 1);
    assert!(failed[0].0.ends_with("beta.txt"));
}
