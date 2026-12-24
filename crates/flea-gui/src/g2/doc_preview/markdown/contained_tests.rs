use super::*;
use crate::dirwake::tests::scratch;
use std::os::unix::fs::symlink;

#[test]
fn only_a_file_really_under_the_folder_opens() {
    let fixture = scratch("md-contained");
    let root = fixture.path();
    let (docs, sub, out) = (
        root.join("docs"),
        root.join("docs/sub"),
        root.join("docs-private"),
    );
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir(&out).unwrap();
    std::fs::write(sub.join("a.png"), "inside").unwrap();
    std::fs::write(out.join("s.png"), "secret").unwrap();
    symlink("sub/a.png", docs.join("near.png")).unwrap();
    symlink(out.join("s.png"), docs.join("far.png")).unwrap();
    symlink(&out, docs.join("folder")).unwrap();
    symlink("loop.png", docs.join("loop.png")).unwrap();
    let opens = |name: &str| open(&docs.join(name), &docs, 100).is_some();
    assert!(opens("sub/a.png") && opens("near.png"));
    assert!(!opens("far.png"), "a link out of the folder");
    assert!(!opens("folder/s.png"), "a folder that is a link out");
    assert!(
        !opens("../docs-private/s.png"),
        "a sibling whose name starts alike"
    );
    assert!(!opens("loop.png") && !opens("none.png") && !opens("sub"));
    assert!(
        open(&sub.join("a.png"), &docs, 5).is_none(),
        "past the limit"
    );
    // A document reached through a link reads the pictures beside it all the same.
    symlink(&docs, root.join("shelf")).unwrap();
    assert!(open(&root.join("shelf/sub/a.png"), &root.join("shelf"), 100).is_some());
}

#[test]
fn a_fifo_is_refused_without_waiting_for_its_writer() {
    let fixture = scratch("md-fifo");
    let pipe = fixture.path().join("pipe.png");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.is_ok_and(|status| status.success()));
    assert!(open(&pipe, fixture.path(), 100).is_none());
}
