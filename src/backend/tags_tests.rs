use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn names_are_canonical_whatever_case_the_caller_uses() {
    assert_eq!(known("red"), Some("Red"));
    assert_eq!(known("GRAY"), Some("Gray"));
    assert_eq!(known("Custom"), None);
}

#[test]
fn a_tag_the_wire_cannot_hold_is_refused_in_a_sentence_that_names_why() {
    assert_eq!(
        apply(&[], "add", "a,b").unwrap_err().msg,
        "a tag cannot contain a comma"
    );
    assert_eq!(
        apply(&[], "add", "  ").unwrap_err().msg,
        "a tag name cannot be empty or hold control characters"
    );
    assert_eq!(
        apply(&[], "add", "a\nb").unwrap_err().msg,
        "a tag name cannot be empty or hold control characters"
    );
}

#[test]
fn parsing_keeps_foreign_names_and_drops_only_empties() {
    assert_eq!(parse(b"Red, Custom ,,Blue"), vec!["Red", "Custom", "Blue"]);
    assert!(parse(b"").is_empty());
    assert!(parse(b",,,").is_empty());
}

#[test]
fn read_and_write_round_trip_in_a_testdir() {
    let d = TestDir::new("tagsround");
    let file = d.file("a.txt", "body");
    assert_eq!(read(&file).unwrap(), Vec::<String>::new());
    write_names(&file, &["Red".to_string(), "Blue".to_string()]).unwrap();
    assert_eq!(read(&file).unwrap(), vec!["Red", "Blue"]);
}

#[test]
fn a_foreign_name_survives_a_toggle_of_a_flea_one() {
    let d = TestDir::new("tagsforeign");
    let file = d.file("a.txt", "body");
    write_names(&file, &["Custom".to_string(), "Red".to_string()]).unwrap();
    let toggled = apply(&read(&file).unwrap(), "toggle", "Red").unwrap();
    assert_eq!(toggled, vec!["Custom"]);
    write_names(&file, &toggled).unwrap();
    assert_eq!(read(&file).unwrap(), vec!["Custom"]);
}

#[test]
fn add_is_case_insensitive_and_remove_is_quiet_when_absent() {
    assert_eq!(apply(&[], "add", "BLUE").unwrap(), vec!["Blue"]);
    assert_eq!(
        apply(&["Red".to_string()], "add", "red").unwrap(),
        vec!["Red"]
    );
    assert_eq!(
        apply(&["Red".to_string()], "remove", "Blue").unwrap(),
        vec!["Red"]
    );
    assert!(apply(&["Red".to_string()], "clear", "Red")
        .unwrap()
        .is_empty());
}

#[test]
fn remove_drops_only_the_named_tag() {
    assert_eq!(
        apply(&["Custom".to_string(), "Red".to_string()], "remove", "Red").unwrap(),
        vec!["Custom"]
    );
}

#[test]
fn a_bad_operation_or_tag_refuses_before_any_syscall() {
    assert!(apply(&[], "paint", "Red").is_err());
    assert!(apply(&[], "add", "").is_err());
    assert!(apply(&[], "add", "a,b").is_err());
}

#[test]
fn copy_keeps_tags_and_an_untagged_source_leaves_the_destination_alone() {
    let d = TestDir::new("tagscopy");
    let src = d.file("src.txt", "body");
    let dst = d.join("dst.txt");
    std::fs::write(&dst, "body").unwrap();
    write_names(&src, &["Green".to_string()]).unwrap();
    copy_tags(&src, &dst);
    assert_eq!(read(&dst).unwrap(), vec!["Green"]);
    let plain = d.file("plain.txt", "body");
    let plain_dst = d.join("plain-dst.txt");
    std::fs::write(&plain_dst, "body").unwrap();
    copy_tags(&plain, &plain_dst);
    assert_eq!(read(&plain_dst).unwrap(), Vec::<String>::new());
}

#[test]
fn restore_puts_back_present_and_absent_alike() {
    let d = TestDir::new("tagsrestore");
    let file = d.file("a.txt", "body");
    write_names(&file, &["Red".to_string()]).unwrap();
    restore(&file, &None).unwrap();
    assert_eq!(read(&file).unwrap(), Vec::<String>::new());
    restore(&file, &Some(b"Blue".to_vec())).unwrap();
    assert_eq!(read(&file).unwrap(), vec!["Blue"]);
}

#[test]
fn a_forced_unsupported_filesystem_refuses_naming_itself() {
    let _guard = SEAM.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let d = TestDir::new("tagsrefuse");
    let file = d.file("a.txt", "body");
    FORCE_UNSUPPORTED.with(|f| f.set(true));
    let err = support_error(&file).expect("the forced seam refuses");
    FORCE_UNSUPPORTED.with(|f| f.set(false));
    assert_eq!(err.where_, "settags");
    assert!(
        err.msg.contains("does not support file tags"),
        "{}",
        err.msg
    );
    assert!(err.msg.contains("nothing was changed"), "{}", err.msg);
    assert_eq!(
        read(&file).unwrap(),
        Vec::<String>::new(),
        "the refusal wrote nothing"
    );
}

#[test]
fn a_supported_filesystem_answers_no_refusal() {
    let _guard = SEAM.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let d = TestDir::new("tagssupport");
    let file = d.file("a.txt", "body");
    assert!(support_error(&file).is_none());
}

// The real probe with no forced seam: procfs answers ENOTSUP, so the row hides there.
#[test]
fn the_real_probe_refuses_procfs_without_the_forced_seam() {
    let dir = Path::new("/proc");
    assert!(
        !dir_supports(dir),
        "lgetxattr user xattrs on procfs answers ENOTSUP"
    );
    let err = support_error(dir).expect("procfs cannot store tags");
    assert_eq!(err.where_, "settags");
    assert!(
        err.msg.contains("does not support file tags"),
        "{}",
        err.msg
    );
}

#[test]
fn row_names_match_the_full_reader_for_every_stored_shape() {
    let d = TestDir::new("tagsknown");
    let file = d.file("a.txt", "body");
    assert_eq!(known_names(&file), Ok(vec![]));
    let long = format!("{},green", "x".repeat(STACK_VALUE));
    for (stored, want) in [
        (&b"Red,Blue"[..], vec!["Red", "Blue"]),
        (b"blue, RED ,Custom,Blue,,", vec!["Blue", "Red"]),
        (b"", vec![]),
        (b"\xff,Gray", vec!["Gray"]),
        ("\u{a0}Red\u{a0}".as_bytes(), vec!["Red"]),
        (long.as_bytes(), vec!["Green"]),
    ] {
        write_raw(&file, stored).unwrap();
        assert_eq!(read_raw(&file).unwrap().as_deref(), Some(stored));
        assert_eq!(known_names(&file), Ok(want), "{stored:?}");
    }
    assert_eq!(known_names(Path::new("/proc")), Err(ENOTSUP));
    assert_eq!(known_names(&d.join("absent")), Err(2));
}

#[test]
fn a_path_longer_than_the_stack_still_reads_its_tags() {
    let d = TestDir::new("tagslong");
    let mut dir = d.path().to_path_buf();
    for _ in 0..3 {
        dir.push("d".repeat(200));
    }
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.txt");
    std::fs::write(&file, "x").unwrap();
    write_names(&file, &["Purple".to_string()]).unwrap();
    assert!(file.as_os_str().len() > STACK_PATH);
    assert_eq!(known_names(&file), Ok(vec!["Purple"]));
}

// Another program empties a long value before the size probe, then tags the file again.
#[test]
fn a_value_that_empties_and_returns_between_reads_never_slices_past_the_buffer() {
    let mut answers = [Err(ERANGE), Ok(0), Ok(3)].into_iter();
    let raw = read_value(|_| answers.next().unwrap(), <[u8]>::to_vec);
    assert!(matches!(raw, Ok(Some(raw)) if raw.is_empty()));
    assert_eq!(answers.next(), Some(Ok(3)), "an empty probe ends the read");

    // A size past the probed buffer is cut to it.
    let mut answers = [Err(ERANGE), Ok(300), Ok(400)].into_iter();
    let raw = read_value(|_| answers.next().unwrap(), <[u8]>::to_vec);
    assert!(matches!(raw, Ok(Some(raw)) if raw.len() == 300));

    let mut answers = [Err(ERANGE), Ok(300), Err(ERANGE)].into_iter();
    let raw = read_value(|_| answers.next().unwrap(), <[u8]>::to_vec);
    assert!(matches!(raw, Err(Unread::Code(ERANGE))));
}
