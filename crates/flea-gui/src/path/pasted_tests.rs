use super::{holds, offer, target, Offer, FLEA, GNOME, KDE_CUT, LONGEST};
use gpui::{
    ClipboardEntry, ClipboardItem, ExternalPaths, Image, ImageFormat, MimePayload,
    MimeRepresentation, SelectionIntent,
};

fn read(text: &str) -> Option<String> {
    target(text, "/files", "/home/gm")
}

#[test]
fn one_pasted_line_reads_as_the_path_bar_reads_it() {
    for (text, path) in [
        ("/srv/a.txt", "/srv/a.txt"),
        ("/srv/a.txt\r\n", "/srv/a.txt"),
        ("/srv/a.txt ", "/srv/a.txt "),
        ("/srv/www/../a.txt", "/srv/a.txt"),
        ("/srv/www/", "/srv/www"),
        ("/", "/"),
        ("~", "/home/gm"),
        ("~/notes.md\n", "/home/gm/notes.md"),
        ("~gm", "/files/~gm"),
        ("sub/a.txt", "/files/sub/a.txt"),
        ("\"/tmp/foo bar.txt\"", "/tmp/foo bar.txt"),
        ("'/tmp/foo bar.txt'\n", "/tmp/foo bar.txt"),
        ("'~/foo bar'", "/home/gm/foo bar"),
        ("'/srv/it'\\''s here.txt'", "/srv/it's here.txt"),
        ("/srv/it's here.txt", "/srv/it's here.txt"),
        ("file:///srv/foo%20bar.txt", "/srv/foo bar.txt"),
        ("file://localhost/srv/a.txt", "/srv/a.txt"),
        ("FILE:///srv/a.txt\r\n", "/srv/a.txt"),
        ("\"file:///srv/a.txt\"", "/srv/a.txt"),
        ("file:///srv/100%/a%2.txt", "/srv/100%/a%2.txt"),
    ] {
        assert_eq!(read(text).as_deref(), Some(path), "{text:?}");
    }
}

#[test]
fn text_that_is_not_one_local_path_reads_as_nothing() {
    let long = format!("/{}", "a".repeat(20_000));
    for text in [
        "",
        " \n",
        "\"\"",
        "/srv/a.txt\n/srv/b.txt",
        "/srv/a.txt\r/srv/b.txt",
        "/srv/a.txt\n\n",
        "/srv/a.txt\r",
        "/srv/a.txt\r\r\n",
        "\n/srv/a.txt",
        "/srv/a\0.txt",
        "/srv/a\u{1b}[31m.txt",
        "/srv/a\tb.txt",
        "gm@box:/srv",
        "box:/srv",
        long.as_str(),
    ] {
        assert_eq!(read(text), None, "{text:?}");
    }
}

#[test]
fn a_prohibited_character_is_refused_before_a_parent_step_drops_it() {
    for text in [
        "\t/tmp",
        "/tmp\u{b}",
        "/bad\0/../tmp",
        "/bad\u{1b}/../tmp",
        "file:///srv/a%00.txt",
        "file:///srv/a%0Ab.txt",
        "file:///bad%00/../tmp",
        "file:///bad%0A/../tmp",
        "file:///bad%C2%85/../tmp",
        "file:///col%FF%0A/../tmp",
    ] {
        assert_eq!(read(text), None, "{text:?}");
    }
}

#[test]
fn an_address_never_becomes_a_relative_path() {
    for text in [
        "https://example.org/a",
        "https://example.org/a b",
        "HTTPS://example.org/../../../etc",
        "ftp://box/a",
        "smb://box/share",
        "x-custom+1.0://a/../../../tmp",
        "mailto:gm@example.org",
        "data:text/plain,a",
        "file:/tmp",
        "file:tmp",
        "file://otherbox/srv/a.txt",
        "'https://example.org/a'",
    ] {
        assert_eq!(read(text), None, "{text:?}");
    }
    for (text, path) in [
        ("Re: notes.txt", "/files/Re: notes.txt"),
        ("./a:b", "/files/a:b"),
        ("12:30.txt", "/files/12:30.txt"),
        ("/srv/a:b", "/srv/a:b"),
    ] {
        assert_eq!(read(text).as_deref(), Some(path), "{text:?}");
    }
}

#[test]
fn quotes_keep_the_spaces_inside_them() {
    for (text, path) in [
        ("'/tmp/report '", "/tmp/report "),
        ("\"/tmp/report \"\r\n", "/tmp/report "),
        ("' lead.txt'", "/files/ lead.txt"),
    ] {
        assert_eq!(read(text).as_deref(), Some(path), "{text:?}");
    }
}

#[test]
fn a_name_that_is_not_utf8_keeps_its_exact_bytes() {
    let exact = "/d/col\u{fffd}\u{0}636f6cff";
    let copied = flea::ui_logic_context_menus::copyas::one(
        exact,
        flea::ui_logic_context_menus::copyas::Format::Uri,
        "",
    );
    assert_eq!(copied, "file:///d/col%FF");
    assert_eq!(read(&copied).as_deref(), Some(exact));
    assert_eq!(
        read("file:///d/col%FF/../a").as_deref(),
        Some("/d/a"),
        "a parent step drops the whole name"
    );
    let under = target("a.txt", exact, "/home/gm").unwrap();
    assert_eq!(under, format!("{exact}/a.txt"));
}

#[test]
fn what_copy_as_quoted_writes_reads_back_as_the_same_path() {
    use flea::{
        bytename,
        ui_logic_context_menus::copyas::{one, Format},
    };
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path};
    for (raw, quoted) in [
        (&b"/d/col\xff"[..], Some(r"$'/d/col\xff'")),
        (b"/d/it's \\x41 \xc3\xa9\xfe/a b", None),
        (b"/d/\xff/plain.txt", None),
        (b"/srv/it's here.txt", Some(r"'/srv/it'\''s here.txt'")),
    ] {
        let exact = bytename::path_text(Path::new(OsStr::from_bytes(raw)));
        let copied = one(&exact, Format::Quoted, "");
        if let Some(quoted) = quoted {
            assert_eq!(copied, quoted);
        }
        assert_eq!(read(&copied).as_deref(), Some(&*exact), "{copied}");
        assert_eq!(read(&format!("{copied}\r\n")).as_deref(), Some(&*exact));
    }
    // A path as long as PATH_MAX allows, every byte of it escaped.
    let long = [b"/d/".to_vec(), vec![0xff; 4093]].concat();
    let exact = bytename::path_text(Path::new(OsStr::from_bytes(&long)));
    let copied = one(&exact, Format::Quoted, "");
    assert_eq!(read(&copied).as_deref(), Some(&*exact));
    assert!(matches!(
        offer(&ClipboardItem::new_string(copied)),
        Offer::Text(_)
    ));
}

#[test]
fn a_byte_quoted_line_with_any_other_escape_reads_as_nothing() {
    for text in [
        r"$'/d/a\n'",
        r"$'/d/a\101'",
        r"$'/d/a\u00e9'",
        r"$'/d/a\xf'",
        r"$'/d/a\xfg'",
        r"$'/d/a\x+f'",
        r"$'/d/a\x'",
        r"$'/d/a\'",
        r"$'/d/a'b'",
        r"$'/d/a' $'b'",
        r"$''",
        r"$'/d/a\x00\xff'",
        r"$'/d/a\x0a\xff'",
        r"$'/d/a\x7f\xff'",
        r"$'/d/a\xc2\x85'",
        r"$'/bad\x1b\xff/../tmp'",
        "$'/d/a\nb'",
    ] {
        assert_eq!(read(text), None, "{text:?}");
    }
    // Only a whole quoted line is decoded, so a name that merely begins like one is itself.
    assert_eq!(read(r"$'a\xff").as_deref(), Some(r"/files/$'a\xff"));
}

#[test]
fn a_listing_that_is_no_folder_gives_a_relative_path_no_start() {
    let read = |text, home| target(text, "flea:recent", home);
    for text in ["a.txt", "sub/a.txt", "just words", "../a"] {
        assert_eq!(read(text, "/home/gm"), None, "{text:?}");
    }
    assert_eq!(read("~", ""), None);
    assert_eq!(read("/srv", "").as_deref(), Some("/srv"));
    assert_eq!(read("~/a", "/home/gm").as_deref(), Some("/home/gm/a"));
}

fn mime(types: &[&str]) -> ClipboardEntry {
    // GPUI fetches one representation and records the names of the rest.
    let fetched = [MimeRepresentation::new(types[0], &b"/srv/a.txt"[..])];
    let payload = MimePayload::new(fetched, SelectionIntent::Copy);
    ClipboardEntry::Mime(payload.with_offered_types(types.iter().map(|&name| name.to_owned())))
}

fn files(paths: &[&str]) -> ClipboardEntry {
    ClipboardEntry::ExternalPaths(ExternalPaths(
        paths.iter().map(std::path::PathBuf::from).collect(),
    ))
}

#[test]
fn an_offer_reads_files_then_an_image_then_text() {
    let text = || ClipboardEntry::from("/srv/a.txt".to_owned());
    let image = || ClipboardEntry::Image(Image::from_bytes(ImageFormat::Jpeg, vec![1]));
    let named = || Offer::Text("/srv/a.txt".into());
    let file = || Offer::File("/srv/a.txt".into());
    for (entries, read) in [
        (vec![text()], named()),
        (vec![mime(&["text/plain"]), text()], named()),
        (
            vec![mime(&["text/plain", "image/png"]), text()],
            Offer::Image,
        ),
        (
            vec![mime(&["text/plain", "image/jpeg"]), text()],
            Offer::Image,
        ),
        (vec![image(), text()], Offer::Image),
        (vec![files(&["/srv/a.txt"]), text()], file()),
        (
            vec![
                mime(&["text/uri-list", "image/png"]),
                files(&["/srv/a.txt"]),
            ],
            file(),
        ),
        (
            vec![files(&["/srv/a.txt", "/srv/b.txt"]), text()],
            Offer::Nothing,
        ),
        (
            vec![mime(&["text/uri-list", "image/png"]), files(&[])],
            Offer::Image,
        ),
        (vec![], Offer::Nothing),
    ] {
        assert_eq!(offer(&ClipboardItem { entries }), read);
    }
}

#[test]
fn text_longer_than_any_path_is_left_unread() {
    let entries = |held: usize| ClipboardItem {
        entries: vec![
            ClipboardEntry::from("a".repeat(held)),
            ClipboardEntry::from("b".to_owned()),
        ],
    };
    assert!(matches!(offer(&entries(LONGEST - 1)), Offer::Text(_)));
    assert_eq!(offer(&entries(LONGEST)), Offer::Nothing);
}

#[test]
fn an_offer_holds_only_the_files_the_backend_read_from_it() {
    let offered = |payload: &[(&str, &str)], paths: &[&str]| ClipboardItem {
        entries: vec![
            ClipboardEntry::Mime(MimePayload::new(
                payload
                    .iter()
                    .map(|(mime, bytes)| MimeRepresentation::new(*mime, bytes.as_bytes().to_vec())),
                SelectionIntent::Copy,
            )),
            ClipboardEntry::ExternalPaths(ExternalPaths(
                paths.iter().map(std::path::PathBuf::from).collect(),
            )),
        ],
    };
    let named = |paths: &[&str]| {
        paths
            .iter()
            .map(|path| path.to_string())
            .collect::<Vec<_>>()
    };
    let (ours, theirs) = ("a".repeat(32), "b".repeat(32));
    let own = offered(&[(FLEA, &format!("cut {ours} 7"))], &["/a"]);
    assert!(holds(&own, &named(&["/a"]), true, &ours));
    assert!(
        !holds(&own, &named(&["/a"]), true, &theirs),
        "another copy of one file"
    );
    let gnome = offered(&[(GNOME, "cut\nfile:///a%20b")], &["/a b"]);
    assert!(holds(&gnome, &named(&["/a b"]), true, ""));
    assert!(
        !holds(&gnome, &named(&["/a b"]), false, ""),
        "a copy is no cut"
    );
    assert!(!holds(&gnome, &named(&["/c"]), true, ""));
    let listed = offered(&[], &["/a", "/b"]);
    assert!(holds(&listed, &named(&["/b", "/a"]), false, ""));
    assert!(!holds(&listed, &named(&["/b"]), false, ""));
    let kde = offered(&[(KDE_CUT, "1")], &["/a"]);
    assert!(holds(&kde, &named(&["/a"]), true, "") && !holds(&kde, &named(&["/a"]), false, ""));
    let text = ClipboardItem::new_string("/a".into());
    assert!(!holds(&text, &named(&["/a"]), false, "") && !holds(&text, &[], false, ""));
}
