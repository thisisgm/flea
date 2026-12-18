//! The keys.toml writer: byte-for-byte round trips, atomic replace, refusal on a moved file, no file before a key.
use super::*;
use crate::backend::testdir::TestDir;
use crate::keys::user::{parse, Chord, Stroke, UserKeys};
use crate::keys::CONTROL;
use std::fs;
use std::os::unix::fs::PermissionsExt;

fn corpus() -> Vec<(String, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/keys/fixtures/user-v043");
    let mut files: Vec<(String, String)> = fs::read_dir(dir)
        .expect("corpus dir")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .map(|path| {
            (
                path.display().to_string(),
                fs::read_to_string(&path).expect("read"),
            )
        })
        .collect();
    files.sort();
    files
}

fn add(keys: &UserKeys, key: &str, action: &str) -> Change {
    let stroke = Stroke::new(key, CONTROL).expect("stroke");
    keys.add_key(&stroke, action, &Chord::Free).expect("add")
}

#[test]
fn an_empty_change_keeps_every_file_byte_for_byte_and_an_edit_keeps_the_rest() {
    let mut edited = 0;
    for (name, text) in corpus() {
        // 02 holds lines TOML itself rejects: the writer leaves such a file alone rather than rewrite it.
        let Ok(same) = apply(&text, &Change::default()) else {
            assert!(toml_edit::Document::parse(text.as_str()).is_err(), "{name}");
            assert_eq!(
                apply(&text, &add(&parse(&text), "F11", "settings")),
                Err(Refusal::Unreadable)
            );
            continue;
        };
        assert_eq!(same, text, "{name}");
        let keys = parse(&text);
        let out = apply(&text, &add(&keys, "F11", "settings")).expect("add");
        assert!(
            out.starts_with(&text),
            "{name}: the old text stays whole above the new entry\n{out}"
        );
        let dropped = apply(
            &out,
            &Change {
                drop: vec![keys.bindings.len()],
                ..Change::default()
            },
        )
        .expect("drop");
        assert_eq!(dropped.trim_end(), text.trim_end(), "{name}");
        edited += 1;
    }
    assert!(edited >= 9, "{edited}");
}

#[test]
fn a_dropped_entry_takes_its_lines_and_leaves_every_comment() {
    let text = "# head\n\n[[ctrl]]\nkey = \"E\" # mine\naction = \"settings\"\n\n# keep me\n[[ctrl]]\nkey = \"T\"\naction = \"none\"\nreplaces = \"openTerminal\"\n# tail\n";
    let keys = parse(text);
    let out = apply(
        text,
        &Change {
            drop: vec![0],
            ..Change::default()
        },
    )
    .expect("drop");
    assert_eq!(out, "# head\n\n\n# keep me\n[[ctrl]]\nkey = \"T\"\naction = \"none\"\nreplaces = \"openTerminal\"\n# tail\n");
    let out = apply(
        text,
        &Change {
            drop: vec![1],
            ..Change::default()
        },
    )
    .expect("drop");
    assert_eq!(
        out,
        "# head\n\n[[ctrl]]\nkey = \"E\" # mine\naction = \"settings\"\n\n# keep me\n# tail\n"
    );
    let out = apply(text, &keys.reset_all()).expect("reset");
    assert_eq!(out, "# head\n\n\n# keep me\n# tail\n");
    assert!(parse(&out).bindings.is_empty() && parse(&out).problems.is_empty());
}

#[test]
fn save_replaces_atomically_through_a_symlink_and_keeps_the_mode() {
    let d = TestDir::new("keys-write");
    let real = d.file("real.toml", "# mine\n");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).expect("mode");
    let link = d.join("keys.toml");
    std::os::unix::fs::symlink(&real, &link).expect("link");
    let then = seen(&link).expect("seen");
    let change = add(&parse("# mine\n"), "F11", "settings");
    assert_eq!(save(&link, &then, &change), Ok(Saved::Written));
    assert!(fs::symlink_metadata(&link)
        .expect("link")
        .file_type()
        .is_symlink());
    let now = fs::read_to_string(&real).expect("real");
    assert_eq!(parse(&now).bindings.len(), 1);
    assert!(now.starts_with("# mine\n"));
    assert_eq!(
        fs::metadata(&real).expect("real").permissions().mode() & 0o777,
        0o600
    );
    // ls -A: marker, file and link; no temp file is left behind.
    assert_eq!(fs::read_dir(d.path()).expect("dir").count(), 3);
}

#[test]
fn a_file_that_changed_since_it_was_read_is_refused_and_left_as_it_is() {
    let d = TestDir::new("keys-moved");
    let file = d.file("keys.toml", "# mine\n");
    let then = seen(&file).expect("seen");
    fs::write(&file, "# mine, edited by hand\n").expect("edit");
    let change = add(&parse("# mine\n"), "F11", "settings");
    assert_eq!(save(&file, &then, &change), Err(Refusal::Changed));
    assert_eq!(
        fs::read_to_string(&file).expect("file"),
        "# mine, edited by hand\n"
    );
    // A file that appeared after the reader found none is refused the same way.
    let fresh = d.join("fresh.toml");
    let absent = seen(&fresh).expect("absent");
    assert_eq!(absent, Seen::Absent);
    fs::write(&fresh, "# someone else\n").expect("appear");
    assert_eq!(save(&fresh, &absent, &change), Err(Refusal::Changed));
    assert_eq!(
        fs::read_to_string(&fresh).expect("fresh"),
        "# someone else\n"
    );
    assert_eq!(fs::read_dir(d.path()).expect("dir").count(), 3);
}

#[test]
fn keys_toml_is_created_only_when_a_key_is_added() {
    let d = TestDir::new("keys-absent");
    let file = d.join("flea/keys.toml");
    let keys = UserKeys::default();
    for change in [
        Change::default(),
        keys.reset_all(),
        keys.reset_action("copy"),
    ] {
        assert_eq!(save(&file, &Seen::Absent, &change), Ok(Saved::Unchanged));
        assert!(!file.exists() && !d.join("flea").exists());
    }
    assert_eq!(
        save(&file, &Seen::Absent, &add(&keys, "F11", "settings")),
        Ok(Saved::Written)
    );
    assert_eq!(
        fs::read_to_string(&file).expect("made"),
        "[[ctrl]]\nkey = \"F11\"\naction = \"settings\"\n"
    );
    // 0644 under the process umask: never executable, never writable by others.
    assert_eq!(
        fs::metadata(&file).expect("made").permissions().mode() & 0o133,
        0
    );
    assert_eq!(fs::read_dir(d.join("flea")).expect("dir").count(), 1);
    // Reset All empties it of bindings but never deletes the person's file.
    let then = seen(&file).expect("seen");
    let reset = parse(&fs::read_to_string(&file).expect("made")).reset_all();
    assert_eq!(save(&file, &then, &reset), Ok(Saved::Written));
    assert!(
        file.is_file()
            && parse(&fs::read_to_string(&file).expect("kept"))
                .bindings
                .is_empty()
    );
}

#[test]
fn an_unreadable_or_full_file_is_never_rewritten() {
    let big = format!("# {}\n", "x".repeat(MAX_BYTES));
    assert_eq!(apply(&big, &Change::default()), Err(Refusal::Unreadable));
    let full: String = (0..MAX_BINDINGS)
        .map(|n| format!("[[code]]\nkey = \"F{}\"\naction = \"copy\"\n", n % 24 + 1))
        .collect();
    let keys = parse(&full);
    assert_eq!(keys.bindings.len(), MAX_BINDINGS);
    assert_eq!(
        apply(&full, &add(&keys, "F11", "settings")),
        Err(Refusal::Full)
    );
    assert_eq!(
        apply(
            &full,
            &Change {
                drop: vec![MAX_BINDINGS],
                ..Change::default()
            }
        ),
        Err(Refusal::Changed)
    );
    let d = TestDir::new("keys-dir");
    assert!(matches!(seen(d.path()), Err(Refusal::Failed(_))));
}

#[test]
fn replace_adds_its_line_to_the_entry_in_place_at_the_entrys_own_indent() {
    let text = "# mine\n   [[ctrl]]\n   key = \"E\"\n   action = \"settings\" # mine\n\n[[ctrl]]\nkey = \"T\"\naction = \"copy\"";
    let change = Change {
        replace: vec![(0, "eject".into()), (1, "openTerminal".into())],
        ..Change::default()
    };
    assert_eq!(
        apply(text, &change).expect("replace"),
        "# mine\n   [[ctrl]]\n   key = \"E\"\n   action = \"settings\" # mine\n   replaces = \"eject\"\n\n[[ctrl]]\nkey = \"T\"\naction = \"copy\"\nreplaces = \"openTerminal\"\n"
    );
    // An entry that already replaces an action, or one this change drops, is not edited.
    let taken = "[[ctrl]]\nkey = \"E\"\naction = \"settings\"\nreplaces = \"eject\"\n";
    assert_eq!(
        apply(
            taken,
            &Change {
                replace: vec![(0, "copy".into())],
                ..Change::default()
            }
        ),
        Err(Refusal::Changed)
    );
    let both = Change {
        drop: vec![0],
        replace: vec![(0, "copy".into())],
        ..Change::default()
    };
    assert_eq!(apply(text, &both), Err(Refusal::Changed));
}

#[test]
fn an_edit_keeps_each_goto_entrys_path_and_reads_it_back() {
    let text = "[[ctrl]]\nkey = \"G\"\naction = \"goto\"\npath = \"~/Downloads\"\n\n[[ctrl]]\nkey = \"E\"\naction = \"goto\"\npath = \"/srv\"\n";
    let change = Change {
        drop: vec![0],
        replace: vec![(1, "eject".into())],
        ..Change::default()
    };
    let out = apply(text, &change).expect("edit");
    assert_eq!(
        out,
        "\n[[ctrl]]\nkey = \"E\"\naction = \"goto\"\npath = \"/srv\"\nreplaces = \"eject\"\n"
    );
    let kept = parse(&out);
    assert_eq!(kept.bindings[0].goto(), Some("/srv"));
}
