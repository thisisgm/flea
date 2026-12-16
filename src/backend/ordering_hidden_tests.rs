use super::*;
use crate::backend::testdir::TestDir;

// Hidden files last (issue 70): a dotfile follows every visible entry for each key in both directions.
#[test]
fn hidden_last_places_dotfiles_after_visible_for_every_key_in_both_directions() {
    let d = TestDir::new("ordering-hiddenlast");
    d.dir("Work");
    d.dir(".cache");
    d.file("notes.md", &"x".repeat(64));
    d.file(".bashrc", "x");
    d.file("photo.jpg", &"x".repeat(8));
    d.file(".shot.jpg", &"x".repeat(1024));
    // Distinct mtimes keep the mtime order from tying into name order.
    for (name, date) in [
        ("notes.md", "2020-01-01"),
        ("Work", "2020-01-02"),
        (".bashrc", "2020-01-03"),
        (".cache", "2020-01-04"),
        ("photo.jpg", "2020-01-05"),
        (".shot.jpg", "2020-01-06"),
    ] {
        let status = std::process::Command::new("touch")
            .args([
                "-d".to_string(),
                date.to_string(),
                d.join(name).to_string_lossy().into_owned(),
            ])
            .status()
            .expect("touch sets the fixture mtime");
        assert!(status.success(), "touch -d {date} on {name}");
    }
    let db = Db::from_str("50:image/jpeg:*.jpg\n50:text/plain:*.md\n");
    let pushed = || {
        let mut l = Listing::new();
        for (name, dir) in [
            ("notes.md", false),
            (".bashrc", false),
            ("Work", true),
            (".cache", true),
            ("photo.jpg", false),
            (".shot.jpg", false),
        ] {
            l.push(name, dir);
        }
        l
    };
    let names = |l: &Listing| {
        (0..l.len())
            .map(|i| l.name(i).to_string())
            .collect::<Vec<_>>()
    };
    let partitioned = |got: &[String]| {
        let first_hidden = got
            .iter()
            .position(|n| n.starts_with('.'))
            .expect("the fixture holds dotfiles");
        got[..first_hidden].iter().all(|n| !n.starts_with('.'))
            && got[first_hidden..].iter().all(|n| n.starts_with('.'))
    };
    for by in ["name", "size", "mtime", "kind"] {
        for desc in [false, true] {
            for folders in [false, true] {
                // groups=true walks the group_rank arm, so the partition is pinned there too.
                for groups in [false, true] {
                    let mut l = pushed();
                    ordered(
                        &mut l,
                        d.path(),
                        &db,
                        SortKey { by, desc },
                        folders,
                        groups,
                        true,
                    )
                    .unwrap();
                    let got = names(&l);
                    assert!(partitioned(&got),
                        "{by} desc={desc} folders={folders} groups={groups} keeps every dotfile last: {got:?}");
                    let mut off = pushed();
                    ordered(
                        &mut off,
                        d.path(),
                        &db,
                        SortKey { by, desc },
                        folders,
                        groups,
                        false,
                    )
                    .unwrap();
                    let old = names(&off);
                    // Only descending name without folders or groups already reads hidden-last, so only that arm asserts equality.
                    if by == "name" && desc && !folders && !groups {
                        assert_eq!(old, got,
                            "{by} desc={desc} folders={folders} groups={groups} is symmetric, so off already reads hidden-last: {old:?}");
                    } else {
                        let first_hidden = old
                            .iter()
                            .position(|n| n.starts_with('.'))
                            .expect("dotfiles");
                        assert!(old[first_hidden..].iter().any(|n| !n.starts_with('.')),
                            "{by} desc={desc} folders={folders} groups={groups} off leaves a visible entry behind a dotfile: {old:?}");
                    }
                }
            }
        }
    }
    // Folders first orders each block: visible folders, visible files, hidden folders, hidden files.
    let mut l = pushed();
    ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: false,
        },
        true,
        false,
        true,
    )
    .unwrap();
    assert_eq!(
        names(&l),
        [
            "Work",
            "notes.md",
            "photo.jpg",
            ".cache",
            ".bashrc",
            ".shot.jpg"
        ]
    );
    // Both directions keep the partition; descending reverses only inside each block.
    let mut down = pushed();
    ordered(
        &mut down,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: true,
        },
        true,
        false,
        true,
    )
    .unwrap();
    assert_eq!(
        names(&down),
        [
            "Work",
            "photo.jpg",
            "notes.md",
            ".cache",
            ".shot.jpg",
            ".bashrc"
        ]
    );
    // Without folders first the blocks still hold, ordered by name alone inside each.
    let mut flat = pushed();
    ordered(
        &mut flat,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: false,
        },
        false,
        false,
        true,
    )
    .unwrap();
    assert_eq!(
        names(&flat),
        [
            "notes.md",
            "photo.jpg",
            "Work",
            ".bashrc",
            ".cache",
            ".shot.jpg"
        ]
    );
    // Off keeps today's order, where a leading dot sorts first.
    let mut today = pushed();
    ordered(
        &mut today,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: false,
        },
        true,
        false,
        false,
    )
    .unwrap();
    assert_eq!(
        names(&today),
        [
            ".cache",
            "Work",
            ".bashrc",
            ".shot.jpg",
            "notes.md",
            "photo.jpg"
        ]
    );
    // Grouped keeps the partition first, then the group rank, then the name inside each.
    let mut grouped = pushed();
    ordered(
        &mut grouped,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: false,
        },
        false,
        true,
        true,
    )
    .unwrap();
    assert_eq!(
        names(&grouped),
        [
            "Work",
            "photo.jpg",
            "notes.md",
            ".cache",
            ".shot.jpg",
            ".bashrc"
        ]
    );
}

#[test]
fn hidden_last_arrives_on_the_request_line_and_absent_means_today() {
    let d = TestDir::new("ordering-hiddenline");
    d.file("b.txt", "text");
    d.file(".a.txt", "text");
    let db = Db::from_str("50:text/plain:*.txt\n");
    let mut l = Listing::new();
    l.push("b.txt", false);
    l.push(".a.txt", false);
    request(&mut l, d.path(), &db, r#"{"c":"list","hiddenLast":true}"#).unwrap();
    assert_eq!((l.name(0), l.name(1)), ("b.txt", ".a.txt"));
    let mut off = Listing::new();
    off.push("b.txt", false);
    off.push(".a.txt", false);
    request(&mut off, d.path(), &db, r#"{"c":"list"}"#).unwrap();
    assert_eq!(
        (off.name(0), off.name(1)),
        (".a.txt", "b.txt"),
        "an older client that never names the flag keeps today's order"
    );
    let mut sort = Listing::new();
    sort.push("b.txt", false);
    sort.push(".a.txt", false);
    request(
        &mut sort,
        d.path(),
        &db,
        r#"{"c":"sort","by":"name","hiddenLast":true}"#,
    )
    .unwrap();
    assert_eq!((sort.name(0), sort.name(1)), ("b.txt", ".a.txt"));
}
