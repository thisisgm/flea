use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn an_identity_read_back_is_the_same_file_and_only_that_one() {
    let dir = TestDir::new("shelf-identity");
    let file = dir.file("report.pdf", "x");
    let said = token(&file);
    assert!(listed(file.clone(), &said).unwrap().current().is_ok());
    std::fs::write(&file, "still being written").unwrap();
    assert!(listed(file.clone(), &said).unwrap().current().is_ok(), "its contents may grow");
    let other = dir.file("other.pdf", "y");
    std::fs::rename(&other, &file).unwrap();
    assert!(listed(file.clone(), &said).unwrap().current().is_err(), "another file at the path is not it");
    assert!(listed(file, "1:2:32768:3:4").unwrap().current().is_err());
}

#[test]
fn a_file_with_the_old_inode_and_another_birth_is_another_file() {
    let dir = TestDir::new("shelf-identity-born");
    let file = dir.file("a", "x");
    let item = ItemIdentity::inspect(&file).unwrap();
    // A filesystem without birth times has nothing to tell the two apart by.
    let Some((secs, nanos)) = item.born() else { return };
    let (dev, ino, kind) = item.parts();
    let earlier = format!("{dev}:{ino}:{kind}:{}:{nanos}", secs - 1);
    assert!(listed(file, &earlier).unwrap().current().is_err());
}

#[test]
fn a_file_that_is_gone_answers_none_and_no_word_but_an_identity_is_read() {
    let dir = TestDir::new("shelf-identity-none");
    assert_eq!(token(&dir.join("gone")), "none");
    for bad in ["", "none", "1:2", "1:2:3:4", "1:2:x", "1:2:3:4:5:6", "1:2:-3", "1:2:99999999999"] {
        assert!(listed(dir.join("a"), bad).is_none(), "{bad} names no file");
    }
}

#[test]
fn a_listing_line_carries_an_identity_only_when_asked() {
    let dir = TestDir::new("shelf-identity-line");
    let file = dir.file("a b.zip", "x").to_string_lossy().to_string();
    assert_eq!(line(9, &file, false), format!("9 {file}"));
    assert_eq!(line(9, &file, true), format!("9 {} {file}", token(Path::new(&file))));
    let words = |text: &[&str]| text.iter().map(|word| word.to_string()).collect::<Vec<_>>();
    assert!(asked(&words(&["3", "both", "--identity"])) && !asked(&words(&["3", "both"])) && !asked(&[]));
}
