use super::*;
use crate::proto::archive::cpio::{MODE_DIR, MODE_FILE};

fn entry(name: &str, mode: u32, size: u64) -> Entry {
    Entry {
        name: name.into(),
        mode,
        size,
        nlink: 1,
        ino: 1,
        uid: 0,
        gid: 0,
        mtime: 0,
    }
}

fn rules(items: &[(&str, bool)]) -> Rules {
    Rules::new(
        items
            .iter()
            .map(|(p, d)| Allowed {
                path: RelPath::parse(p).unwrap(),
                is_directory: *d,
                size: None,
            })
            .collect(),
        Limits {
            max_entries: 10,
            max_total: 1000,
        },
    )
}

// spec: SEC-1
#[test]
fn refuses_unsafe_paths() {
    for name in [
        "/etc/x",
        "../x",
        "./../x",
        "a/../../x",
        "a//b",
        "./",
        "",
        "a/./b",
        "a\\b",
        "a\nb",
        "photo\u{202e}gpj.exe",
        "a/\u{2067}b",
    ] {
        assert!(RelPath::parse(name).is_err(), "accepted {name:?}");
    }
    assert!(RelPath::parse("\u{200f}\u{5e9}\u{5dc}\u{5d5}\u{5dd}.jpg").is_ok());
    assert_eq!(RelPath::parse("./a/b").unwrap().to_string(), "a/b");
    assert_eq!(RelPath::parse("a").unwrap().to_string(), "a");
}

// spec: SEC-1
#[test]
fn knows_names_windows_would_change() {
    for name in [
        "C:x",
        "a.txt:stream",
        "CON",
        "nul.txt",
        "Com1.jpg",
        "LPT9",
        "COM\u{b9}",
        "aux .txt",
        "a.",
        "a ",
        "a?b",
        "a*b",
        "a|b",
        "a\"b",
        "<a>",
    ] {
        assert!(!is_windows_name(name), "accepted {name:?}");
    }
    for name in ["IMG_0049.HEIC", "CONTRACT.pdf", "COM10", "a.b.c", ".hidden"] {
        assert!(is_windows_name(name), "refused {name:?}");
    }
}

// spec: SEC-1
#[test]
fn refuses_links_and_special_files() {
    let mut r = rules(&[("x", false)]);
    assert!(matches!(
        r.check(&entry("./x", 0o120777, 3)),
        Err(Error::Unsupported(_))
    ));
    assert!(matches!(
        r.check(&entry("./x", 0o020644, 0)),
        Err(Error::Unsupported(_))
    ));
    let mut hard = entry("./x", MODE_FILE | 0o644, 3);
    hard.nlink = 2;
    assert!(matches!(r.check(&hard), Err(Error::Unsupported(_))));
}

// spec: UP-7, UP-7a
#[test]
fn allows_only_what_the_ask_listed() {
    let mut r = rules(&[("a.txt", false), ("Folder", true)]);
    assert_eq!(r.check(&entry(".", MODE_DIR | 0o755, 0)), Ok(Item::Root));
    assert!(matches!(
        r.check(&entry("./a.txt", MODE_FILE | 0o644, 5)),
        Ok(Item::File(_))
    ));
    assert!(matches!(
        r.check(&entry("./Folder", MODE_DIR | 0o755, 0)),
        Ok(Item::Dir(_))
    ));
    assert!(matches!(
        r.check(&entry("./Folder/b/c.txt", MODE_FILE | 0o644, 5)),
        Ok(Item::File(_))
    ));
    assert_eq!(
        r.check(&entry("./._a.txt", MODE_FILE | 0o644, 5)),
        Ok(Item::Skip)
    );
    assert_eq!(
        r.check(&entry("./Folder/._c.txt", MODE_FILE | 0o644, 5)),
        Ok(Item::Skip)
    );
    assert!(matches!(
        r.check(&entry("./other", MODE_FILE | 0o644, 5)),
        Err(Error::NotAsked(_))
    ));
    assert!(matches!(
        r.check(&entry("./._other", MODE_FILE | 0o644, 5)),
        Err(Error::NotAsked(_))
    ));
    // A listed file arriving as a directory, and the reverse.
    let mut r = rules(&[("a", false), ("d", true)]);
    assert!(matches!(
        r.check(&entry("./a", MODE_DIR | 0o755, 0)),
        Err(Error::NotAsked(_))
    ));
    assert!(matches!(
        r.check(&entry("./d", MODE_FILE | 0o644, 0)),
        Err(Error::NotAsked(_))
    ));
    assert!(matches!(
        r.check(&entry("./a/x", MODE_FILE | 0o644, 0)),
        Err(Error::NotAsked(_))
    ));
}

#[test]
fn refuses_duplicates() {
    let mut r = rules(&[("a", false)]);
    r.check(&entry("./a", MODE_FILE | 0o644, 1)).unwrap();
    assert!(matches!(
        r.check(&entry("a", MODE_FILE | 0o644, 1)),
        Err(Error::Duplicate(_))
    ));
}

// spec: UP-2a, UP-7, UP-7a
#[test]
fn wrapped_photos_are_flattened_without_allowing_other_entries_or_collisions() {
    let mut r = rules(&[("wrap-one/one.jpg", false), ("wrap-two/two.jpg", false)]);
    assert_eq!(
        r.check(&entry("./wrap-one", MODE_DIR | 0o755, 0)),
        Ok(Item::Skip)
    );
    assert_eq!(
        r.check(&entry("./wrap-one/one.jpg", MODE_FILE | 0o644, 3)),
        Ok(Item::File(RelPath::file_name("one.jpg").unwrap()))
    );
    assert_eq!(
        r.check(&entry("./wrap-one/._one.jpg", MODE_FILE | 0o644, 2)),
        Ok(Item::Skip)
    );
    assert_eq!(
        r.check(&entry("./wrap-two", MODE_DIR | 0o755, 0)),
        Ok(Item::Skip)
    );
    assert_eq!(
        r.check(&entry("./wrap-two/two.jpg", MODE_FILE | 0o644, 3)),
        Ok(Item::File(RelPath::file_name("two.jpg").unwrap()))
    );
    assert!(matches!(
        r.check(&entry("./other", MODE_DIR | 0o755, 0)),
        Err(Error::NotAsked(_))
    ));
    assert!(matches!(
        r.check(&entry("./wrap-one/other.jpg", MODE_FILE | 0o644, 1)),
        Err(Error::NotAsked(_))
    ));
    assert!(matches!(
        r.check(&entry("./wrap-one/one.jpg", MODE_FILE | 0o644, 1)),
        Err(Error::Duplicate(_))
    ));

    let mut r = rules(&[("a/photo.jpg", false), ("b/photo.jpg", false)]);
    r.check(&entry("./a/photo.jpg", MODE_FILE | 0o644, 1))
        .unwrap();
    assert!(matches!(
        r.check(&entry("./b/photo.jpg", MODE_FILE | 0o644, 1)),
        Err(Error::Duplicate(_))
    ));
    let mut r = rules(&[("a/photo.jpg", false)]);
    assert_eq!(
        r.check(&entry("./a/photo.jpg", MODE_FILE | 0o644, 1001)),
        Err(Error::TooLarge)
    );
    assert!(matches!(
        r.check(&entry("./a/photo.jpg", 0o120777, 1)),
        Err(Error::Unsupported(_))
    ));
}

// spec: SEC-3
#[test]
fn enforces_limits() {
    let mut r = rules(&[("d", true)]);
    assert_eq!(
        r.check(&entry("./d/big", MODE_FILE | 0o644, 1001)),
        Err(Error::TooLarge)
    );
    let mut r = rules(&[("d", true)]);
    for i in 0..10 {
        r.check(&entry(&format!("./d/{i}"), MODE_FILE | 0o644, 0))
            .unwrap();
    }
    assert_eq!(
        r.check(&entry("./d/x", MODE_FILE | 0o644, 0)),
        Err(Error::TooManyEntries)
    );
}

// spec: SEC-2
#[test]
fn names_collisions() {
    assert_eq!(collision_name("photo.jpg", 1), "photo (1).jpg");
    assert_eq!(collision_name("README", 2), "README (2)");
    assert_eq!(collision_name(".bashrc", 1), ".bashrc (1)");
}

#[test]
fn limits_files_and_directory_totals_to_accepted_sizes() {
    let items = [
        Allowed {
            path: RelPath::parse("photo").unwrap(),
            is_directory: false,
            size: Some(4),
        },
        Allowed {
            path: RelPath::parse("folder").unwrap(),
            is_directory: true,
            size: Some(10),
        },
    ];
    let mut r = Rules::new(items.to_vec(), Limits::default());
    assert_eq!(
        r.check(&entry("./photo", MODE_FILE, 5)),
        Err(Error::TooLarge)
    );

    let mut r = Rules::new(items.to_vec(), Limits::default());
    r.check(&entry("./photo", MODE_FILE, 4)).unwrap();
    // Metadata is discarded and still has the global archive bound.
    assert_eq!(
        r.check(&entry("./._photo", MODE_FILE, 50)).unwrap(),
        Item::Skip
    );
    r.check(&entry("./folder/one", MODE_FILE, 6)).unwrap();
    r.check(&entry("./folder/two", MODE_FILE, 4)).unwrap();
    assert_eq!(
        r.check(&entry("./folder/three", MODE_FILE, 1)),
        Err(Error::TooLarge)
    );

    let mut mixed = items.to_vec();
    mixed[0].size = None;
    let mut r = Rules::new(mixed, Limits::default());
    r.check(&entry("./photo", MODE_FILE, 20)).unwrap();
    assert_eq!(
        r.check(&entry("./folder/one", MODE_FILE, 11)),
        Err(Error::TooLarge)
    );
}
