use super::*;
use crate::backend::testdir::TestDir;

fn held(at: &Path, target: &str) -> bool {
    holds(at, &at.symlink_metadata().unwrap(), OsStr::new(target))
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
        ("link", "file", "file"),
        ("a/link", "file", "../file"),
        ("a/b/link", "a/file", "../file"),
        ("a/b/link", "a/b/file", "file"),
        ("a/b/link", "a", "../"),
        ("link", "", "."),
        ("a/link", "", "../"),
    ] {
        assert!(same_parts(&way_to(Path::new(link), Path::new(target)), Path::new(shown)), "{link} to {target}");
        assert!(!same_parts(&way_to(Path::new(link), Path::new(target)), Path::new("../../other")), "{link} to {target}");
    }
    let from = |source: &str| served(Path::new(source)).map(Path::to_path_buf);
    assert_eq!(from("me@nas:/srv/files"), Some(PathBuf::from("/srv/files")));
    assert_eq!(from("me@[fe80::1]:/a:/b"), Some(PathBuf::from("/a:/b")));
    assert_eq!((from("me@nas:"), from("me@nas:files")), (None, None));
}
