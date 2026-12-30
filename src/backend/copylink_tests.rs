use super::*;
use crate::backend::testdir::TestDir;

fn held(at: &Path, target: &str) -> bool {
    holds(at, &at.symlink_metadata().unwrap(), OsStr::new(target)) == Seen::Ours
}

#[test]
fn a_link_is_told_by_the_bytes_of_its_target() {
    let d = TestDir::new("linkbytes");
    let (link, file) = (d.join("link"), d.file("file", "12345"));
    for (stored, others) in [("file", ["file/", "./file", "files"]), ("a/b", ["a//b", "a/./b", "a/b/"])] {
        symlink(stored, &link).unwrap();
        assert!(held(&link, stored), "{stored}");
        for other in others {
            assert!(!held(&link, other), "{stored} is not {other}");
        }
        std::fs::remove_file(&link).unwrap();
    }
    assert!(!held(&file, "file/"), "a file of the target's length is no link");
}

// The way sshfs writes an absolute target: up from the link's folder, then down from the served folder.
#[test]
fn an_absolute_target_has_one_way_from_its_link() {
    for (link, target, shown) in [
        ("link", "/srv/file", "file"),
        ("a/link", "/srv/file", "../file"),
        ("a/b/link", "/srv/a/file", "../file"),
        ("a/b/link", "/srv/a/b/file", "file"),
        ("a/b/link", "/srv/a", "../"),
        ("link", "/srv", "."),
        ("a/link", "/srv", "../"),
    ] {
        assert_eq!(way_to(Path::new(link), b"/srv", target.as_bytes()).as_deref(), Some(shown.as_bytes()), "{link} to {target}");
    }
    for (link, target) in [("link", "/srvs/file"), ("link", "/file"), ("a", "/srv/a/file")] {
        assert_eq!(way_to(Path::new(link), b"/srv", target.as_bytes()), None, "{link} to {target}");
    }
    let from = |source: &'static str| served(Path::new(source));
    assert_eq!((from("me@nas:/srv/files"), from("me@nas:/srv/")), (Some(&b"/srv/files"[..]), Some(&b"/srv"[..])));
    assert_eq!((from("me@[fe80::1]:/a:/b"), from("me@nas:/")), (Some(&b"/a:/b"[..]), Some(&b""[..])));
    assert_eq!((from("me@nas:"), from("me@nas:files")), (None, None));
}

// Every answer has the length the link was made with, so only the way itself tells this link from another one.
#[test]
fn a_rewritten_target_is_told_by_its_exact_bytes() {
    let seen = |source: &str, link: &str, target: &str, shown: &str| {
        rewritten(Path::new(link), Path::new(source), target.as_bytes(), shown.as_bytes())
    };
    for (link, target, shown, answer) in [
        ("link", "/srv/two", "two", Seen::Ours),
        ("link", "/srv/two", "two/", Seen::Replaced),
        ("link", "/srv/two", "two/////", Seen::Replaced),
        ("link", "/srv/two", "./two", Seen::Replaced),
        ("link", "/srv/two", "one", Seen::Replaced),
        ("link", "/srv/two", "/srv/one", Seen::Replaced),
        ("link", "/etc/two", "two", Seen::Replaced),
        ("link", "srv/two", "two", Seen::Replaced),
        ("link", "/srv", ".", Seen::Ours),
        ("a/link", "/srv", "../", Seen::Ours),
        ("a/link", "/srv", "..", Seen::Replaced),
        // A relative link of these bytes has the same length and is shown just the same.
        ("a/b/link", "/srv/two", "../../two", Seen::Ours),
        // "/srv//////two" has the same length and is shown just the same.
        ("a/link", "/srv/a/../two", "../two", Seen::Hidden),
        ("a/b/link", "/srv/a", "../", Seen::Ours),
        // The slashes of a loose target are not all told by the way, and the wrong ones still are.
        ("link", "/srv/file/", "file/", Seen::Hidden),
        ("link", "/srv/file/", "file", Seen::Replaced),
        ("link", "/srv//file", "file", Seen::Hidden),
        ("link", "/srv//file", "file/", Seen::Replaced),
    ] {
        assert_eq!(seen("me@nas:/srv", link, target, shown), answer, "{link}: {target} shown as {shown}");
    }
    assert_eq!(seen("me@nas:/s", "a/link", "/s/two", "../two"), Seen::Hidden);
    for source in ["me@nas:", "me@nas:srv"] {
        assert_eq!(seen(source, "link", "/srv/two", "two"), Seen::Hidden, "{source}");
        assert_eq!(seen(source, "link", "/srv/two", "one"), Seen::Replaced, "{source}");
        assert_eq!(seen(source, "link", "/srv/two", "two/////"), Seen::Replaced, "{source}");
    }
}

// A relative target is shown as it is. An absolute one that sshfs rewrites to the same bytes needs another length to be told from it.
#[test]
fn a_relative_target_counts_only_while_no_absolute_one_can_pass_for_it() {
    for (source, link, target, answer) in [
        ("me@nas:/srv", "link", "two", Seen::Ours),
        ("me@nas:/srv", "a/link", "../two", Seen::Ours),
        ("me@nas:/s", "a/link", "../two", Seen::Hidden),
        ("me@nas://s/", "a/link", "../two", Seen::Hidden),
        // The drive shows /s/../two like this, which is just as long.
        ("me@nas:/s", "a/link", "../../two", Seen::Hidden),
        ("me@nas:/s", "a/b/link", "../../two", Seen::Hidden),
        // The drive would show the shorter way to an item beside the link, so this one is only ever relative.
        ("me@nas:/s", "a/b/link", "../b/two", Seen::Ours),
        ("me@nas:/", "a/link", "../two", Seen::Hidden),
        ("me@nas:", "link", "two", Seen::Ours),
        ("me@nas:", "a/link", "../two", Seen::Hidden),
        ("me@nas:/s", "a/link", "/s/two", Seen::Ours),
    ] {
        assert_eq!(unchanged(Path::new(link), Path::new(source), target.as_bytes()), answer, "{source} {link}: {target}");
    }
    assert_eq!(shortest(Path::new("a/link"), b"/srv", b"../two"), Some(8));
    assert_eq!(shortest(Path::new("a/link"), b"/srv", b"../"), Some(4));
    assert_eq!(shortest(Path::new("link"), b"", b"."), Some(1));
}
