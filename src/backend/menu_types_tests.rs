use super::*;
use crate::backend::menu_many::table::table;
use crate::backend::menu_registry::Registry;
use crate::backend::testdir::TestDir;
use crate::backend::trashmanifest::Cancellation;
use std::path::Path;

fn root(sandbox: &TestDir, name: &str, bytes: &[u8]) -> PathBuf {
    let mime = sandbox.dir(&format!("{name}/mime"));
    std::fs::write(mime.join("mime.cache"), bytes).unwrap();
    sandbox.join(name)
}

fn certain(types: &NameTypes, path: &Path) -> Option<String> {
    let item = Selected::inspect(path.to_str().unwrap()).unwrap();
    types
        .certain(&item, &item.current().unwrap())
        .map(str::to_string)
}

fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

#[test]
fn a_name_is_certain_only_when_every_table_agrees_on_one_type() {
    let sandbox = TestDir::new("menu-types-names");
    let system = table(&[
        ("*.txt", "text/plain", false),
        ("*.gz", "application/gzip", false),
        ("*.tar.gz", "application/x-tar-gz", false),
        ("*.c", "text/x-csrc", false),
        ("*.c", "text/x-csrc", true),
        ("*.C", "text/x-c++src", true),
        ("*.pot", "application/vnd.ms-powerpoint", false),
        ("*.pot", "text/x-gettext", false),
        ("*.csv", "text/csv", false),
        ("*~", "application/x-trash", false),
        ("makefile", "text/x-makefile", false),
        ("core", "application/x-core", true),
        ("*.[1-9]", "application/x-troff-man", false),
        ("readme*", "text/x-readme", false),
    ]);
    let home = table(&[
        ("*.csv", "application/x-mine", false),
        ("*.gz", "application/gzip", false),
    ]);
    let system = root(&sandbox, "system", &system);
    let types = NameTypes::from_roots(vec![sandbox.join("absent"), system.clone()]);
    let both = NameTypes::from_roots(vec![root(&sandbox, "home", &home), system]);
    for (name, one, two) in [
        ("a.txt", Some("text/plain"), Some("text/plain")),
        ("A.TXT", Some("text/plain"), Some("text/plain")),
        (".txt", Some("text/plain"), Some("text/plain")),
        (
            "a.txt~",
            Some("application/x-trash"),
            Some("application/x-trash"),
        ),
        ("a.tar.gz", Some("application/x-tar-gz"), None),
        ("a.csv", Some("text/csv"), None),
        ("a.c", Some("text/x-csrc"), Some("text/x-csrc")),
        ("a.C", None, None),
        ("a.pot", None, None),
        ("Makefile", Some("text/x-makefile"), Some("text/x-makefile")),
        (
            "core",
            Some("application/x-core"),
            Some("application/x-core"),
        ),
        ("CORE", None, None),
        (
            "a.1",
            Some("application/x-troff-man"),
            Some("application/x-troff-man"),
        ),
        ("readme.txt", None, None),
        ("noext", None, None),
        ("a.unknown", None, None),
    ] {
        assert_eq!(types.by_name(name), one, "{name}");
        assert_eq!(both.by_name(name), two, "{name} with a home table");
    }
}

#[test]
fn a_table_gio_would_read_differently_leaves_every_name_to_gio() {
    let sandbox = TestDir::new("menu-types-broken");
    let good = table(&[("*.txt", "text/plain", false)]);
    let system = root(&sandbox, "system", &good);
    let mut newer = good.clone();
    newer[1] = 2;
    for (name, bytes) in [
        ("newer", newer.as_slice()),
        ("empty", &[]),
        ("short", &good[..39]),
    ] {
        let types = NameTypes::from_roots(vec![root(&sandbox, name, bytes), system.clone()]);
        assert_eq!(types.by_name("a.txt"), None, "{name}");
    }
    for cut in 40..good.len() {
        let types = NameTypes::from_roots(vec![root(&sandbox, "cut", &good[..cut])]);
        assert!(
            matches!(types.by_name("a.txt"), None | Some("text/plain")),
            "cut at {cut}"
        );
    }
}

#[test]
fn corrupted_offsets_and_huge_counts_fall_back_cleanly() {
    let sandbox = TestDir::new("menu-types-corrupt");
    let good = table(&[
        ("*.txt", "text/plain", false),
        ("makefile", "text/x-makefile", false),
    ]);

    for (label, header) in [
        ("max-literals", LITERALS),
        ("max-suffixes", SUFFIXES),
        ("max-patterns", PATTERNS),
    ] {
        let mut bad = good.clone();
        put_u32(&mut bad, header, u32::MAX);
        assert!(Cache::parse(bad).is_none(), "{label}");
    }

    // Overflowing table counts in literals, suffixes, and patterns are rejected on load.
    for (label, header) in [
        ("huge-literals", LITERALS),
        ("huge-suffixes", SUFFIXES),
        ("huge-patterns", PATTERNS),
    ] {
        let mut bad = good.clone();
        let list = u32::from_be_bytes(bad[header..header + 4].try_into().unwrap()) as usize;
        put_u32(&mut bad, list, u32::MAX);
        let types = NameTypes::from_roots(vec![root(&sandbox, label, &bad)]);
        assert_eq!(types.by_name("a.txt"), None, "{label}");
    }

    // Crafted pattern table that fits in 4 MiB but exceeds MAX_PATTERNS is dropped on load.
    let pat_count = MAX_PATTERNS + 1;
    let mut huge_pats = vec![0u8; HEADER_BYTES + 16 + pat_count * ENTRY_BYTES];
    huge_pats[..4].copy_from_slice(&[0, 1, 0, 2]);
    put_u32(&mut huge_pats, LITERALS, HEADER_BYTES as u32);
    put_u32(&mut huge_pats, SUFFIXES, (HEADER_BYTES + 4) as u32);
    put_u32(&mut huge_pats, PATTERNS, (HEADER_BYTES + 12) as u32);
    put_u32(&mut huge_pats, HEADER_BYTES + 12, pat_count as u32);
    assert!(Cache::parse(huge_pats).is_none(), "oversized pattern list");

    // Crafted suffix node with 200k case-sensitive zero terminals is bounded and returns None.
    let term_count = 200_000usize;
    let header_end = HEADER_BYTES + 16;
    let root_off = header_end;
    let child_off = root_off + ENTRY_BYTES;
    let mut dos = vec![0u8; child_off + term_count * ENTRY_BYTES];
    dos[..4].copy_from_slice(&[0, 1, 0, 2]);
    put_u32(&mut dos, LITERALS, HEADER_BYTES as u32);
    put_u32(&mut dos, SUFFIXES, (HEADER_BYTES + 4) as u32);
    put_u32(&mut dos, HEADER_BYTES + 4, 1);
    put_u32(&mut dos, HEADER_BYTES + 8, root_off as u32);
    put_u32(&mut dos, PATTERNS, (HEADER_BYTES + 12) as u32);
    put_u32(&mut dos, root_off, u32::from(b'a'));
    put_u32(&mut dos, root_off + 4, term_count as u32);
    put_u32(&mut dos, root_off + 8, child_off as u32);
    for i in 0..term_count {
        put_u32(
            &mut dos,
            child_off + i * ENTRY_BYTES + 8,
            CASE_SENSITIVE as u32,
        );
    }
    let types = NameTypes::from_roots(vec![root(&sandbox, "dos-suffix", &dos)]);
    assert_eq!(types.by_name("aaaa"), None);

    // Suffix child node pointing past EOF or overflowing offset falls back cleanly.
    let mut bad_child = good.clone();
    let suf = u32::from_be_bytes(bad_child[SUFFIXES..SUFFIXES + 4].try_into().unwrap()) as usize;
    let root_nodes = u32::from_be_bytes(bad_child[suf + 4..suf + 8].try_into().unwrap()) as usize;
    put_u32(&mut bad_child, root_nodes + 4, u32::MAX);
    put_u32(&mut bad_child, root_nodes + 8, u32::MAX);
    let types = NameTypes::from_roots(vec![root(&sandbox, "bad-child", &bad_child)]);
    assert_eq!(types.by_name("a.txt"), None);
}

#[test]
fn non_ascii_utf8_suffix_never_false_matches_latin1_bytes() {
    let sandbox = TestDir::new("menu-types-ucs4");
    let bytes = table(&[
        ("*.Â©", "application/x-latin-pair", false),
        ("*.é", "application/x-accent", false),
        ("*.txt", "text/plain", false),
        ("*.csv", "text/csv", false),
        ("*é.csv", "application/x-accent-csv", false),
    ]);
    let types = NameTypes::from_roots(vec![root(&sandbox, "ucs4", &bytes)]);
    assert_eq!(
        types.by_name("foo.©"),
        None,
        "UTF-8 bytes [0xC2, 0xA9] must never match *.Â©"
    );
    assert_eq!(types.by_name("foo.é"), None);
    assert_eq!(types.by_name("foo.É"), None);
    assert_eq!(types.by_name("café.txt"), Some("text/plain"));
    assert_eq!(types.by_name("foo.é.csv"), None);
    assert_eq!(types.by_name("foo.É.csv"), None);
}

#[test]
fn duplicate_literal_entries_scan_neighbors_and_fall_back_on_conflict() {
    let sandbox = TestDir::new("menu-types-dup-lit");
    let bytes = table(&[
        ("aaa", "text/x-aaa", false),
        ("conflict", "text/x-one", false),
        ("conflict", "text/x-two", false),
        ("mmm", "text/x-mmm", false),
        ("same", "text/x-same", false),
        ("same", "text/x-same", false),
        ("twin-diff", "text/x-one", false),
        ("twin-diff", "text/x-two", true),
        ("twin-same", "text/x-one", false),
        ("twin-same", "text/x-one", true),
        ("zzz", "text/x-zzz", false),
    ]);
    let types = NameTypes::from_roots(vec![root(&sandbox, "dups", &bytes)]);
    assert_eq!(types.by_name("conflict"), None);
    assert_eq!(types.by_name("CONFLICT"), None);
    assert_eq!(types.by_name("twin-diff"), None);
    assert_eq!(types.by_name("TWIN-DIFF"), None);
    assert_eq!(types.by_name("twin-same"), None);
    assert_eq!(types.by_name("TWIN-SAME"), None);
    assert_eq!(types.by_name("same"), Some("text/x-same"));
    assert_eq!(types.by_name("SAME"), Some("text/x-same"));
    assert_eq!(types.by_name("aaa"), Some("text/x-aaa"));
    assert_eq!(types.by_name("zzz"), Some("text/x-zzz"));
}

#[test]
fn an_item_that_is_not_a_plain_file_is_typed_by_its_kind_or_by_gio() {
    let sandbox = TestDir::new("menu-types-kinds");
    let table = table(&[("*.txt", "text/plain", false)]);
    let types = NameTypes::from_roots(vec![root(&sandbox, "system", &table)]);
    let text = sandbox.file("a.txt", "text\n");
    let link = sandbox.join("link.txt");
    std::os::unix::fs::symlink(&text, &link).unwrap();
    assert_eq!(certain(&types, &text).as_deref(), Some("text/plain"));
    assert_eq!(
        certain(&types, &link),
        None,
        "a link is typed by what it reaches"
    );
    let empty = certain(&types, &sandbox.file("empty.txt", ""));
    assert_eq!(empty.as_deref(), Some("application/x-zerosize"));
    let folder = certain(&types, &sandbox.dir("folder.txt"));
    assert_eq!(folder.as_deref(), Some("inode/directory"));
    let bridge = sandbox.path().to_str().unwrap();
    let smb_dir = sandbox.dir("smb-share:server=nas,share=docs");
    let smb_text = smb_dir.join("a.txt");
    let smb_empty = smb_dir.join("empty_gvfs.txt");
    let smb_link = smb_dir.join("link.txt");
    std::fs::write(&smb_text, "text
").unwrap();
    std::fs::write(&smb_empty, "").unwrap();
    std::os::unix::fs::symlink(&smb_text, &smb_link).unwrap();
    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        assert_eq!(certain(&types, &smb_text).as_deref(), Some("text/plain"));
        assert_eq!(
            certain(&types, &smb_empty).as_deref(),
            Some("text/plain"),
            "name-typed gvfs backends type empty named files by name, not x-zerosize"
        );
        assert_eq!(
            certain(&types, &smb_link),
            None,
            "links still go to gio on gvfs"
        );
    });
}

#[test]
fn gvfs_provider_typed_backends_ask_gio_while_name_typed_stay_fast() {
    let sandbox = TestDir::new("menu-types-gvfs-schemes");
    let table = table(&[("*.txt", "text/plain", false), ("*.log", "text/x-log", false)]);
    let types = NameTypes::from_roots(vec![root(&sandbox, "system", &table)]);
    let bridge = sandbox.path().to_str().unwrap();
    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        for share in [
            "dav:host=nas.local,ssl=false",
            "davs:host=nas.local",
            "http:host=nas.local",
            "https:host=nas.local",
            "onedrive:host=graph.microsoft.com",
            "gphoto2:host=usb%3A001%2C010",
            "google-drive:host=gmail.com,user=u",
        ] {
            let file = sandbox.path().join(share).join("server.log");
            let dir = sandbox.path().join(share).join("sub");
            assert_eq!(
                types.certain_gvfs(&file, false, true),
                None,
                "{share} must defer regular files to gio"
            );
            assert_eq!(
                types.certain_gvfs(&dir, true, false),
                Some("inode/directory"),
                "{share} folders stay inode/directory"
            );
        }
        for share in [
            "smb-share:server=nas,share=docs",
            "smb-server:server=nas",
            "sftp:host=nas.local",
            "ftp:host=nas.local",
            "ftps:host=nas.local",
            "nfs:host=nas.local",
            "mtp:host=phone",
        ] {
            let file = sandbox.path().join(share).join("notes.txt");
            assert_eq!(
                types.certain_gvfs(&file, false, true),
                Some("text/plain"),
                "{share} stays fast via filename typing"
            );
        }
    });
}

// Every glob this system knows, as a name in both cases, inside a longer name, and over text, PNG and empty content.
#[test]
fn every_certain_type_is_the_one_gio_gives() {
    let sandbox = TestDir::new("menu-types-gio");
    let mut names = std::collections::BTreeSet::new();
    for text in flea::mime_dirs::read_mime_files_high_to_low("globs2") {
        // Sample line: "50:image/jpeg:*.jpeg".
        for glob in text.lines().filter_map(|line| line.split(':').nth(2)) {
            let plain = glob.replace(['*', '[', ']', '?', '/'], "1");
            names.extend([plain.to_uppercase(), format!("{plain}.txt"), plain]);
        }
    }
    let contents: [(&str, &[u8]); 3] = [
        ("text", b"text\n"),
        ("png", b"\x89PNG\r\n\x1a\n"),
        ("empty", b""),
    ];
    let mut paths = Vec::new();
    for (kind, body) in contents {
        let dir = sandbox.dir(kind);
        for name in names.iter().filter(|name| !name.is_empty()) {
            std::fs::write(dir.join(name), body).unwrap();
            paths.push(dir.join(name));
        }
    }
    let types = NameTypes::load();
    let mut settled = 0;
    for batch in paths.chunks(256) {
        let mut args: Vec<&std::ffi::OsStr> = vec![
            "info".as_ref(),
            "--attributes=standard::content-type".as_ref(),
        ];
        args.extend(batch.iter().map(|path| path.as_os_str()));
        let info = Registry::default()
            .query(&args, &Cancellation::default())
            .unwrap();
        let gio: Vec<_> = info
            .lines()
            .filter_map(|line| line.strip_prefix("  standard::content-type: "))
            .collect();
        assert_eq!(gio.len(), batch.len());
        for (path, gio) in batch.iter().zip(gio) {
            if let Some(mime) = certain(&types, path) {
                assert_eq!(mime, gio, "{}", path.display());
                settled += 1;
            }
        }
    }
    assert!(
        settled >= names.len(),
        "{settled} of {} settled",
        paths.len()
    );
}
