use super::*;
use crate::backend::testdir::TestDir;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

fn selecting(path: &OsStr) -> Option<Vec<OsString>> {
    Some(vec![OsString::from("--gui"), OsString::from("--select"), path.to_os_string()])
}

#[test]
fn reveal_asks_the_window_to_select_the_row_without_a_new_window() {
    let dir = TestDir::new("shelf-reveal");
    let file = dir.file("report.pdf", "x");
    assert_eq!(reveal_args(file.to_str().unwrap()), selecting(file.as_os_str()));
    assert_eq!(reveal_args(dir.path().join("gone.pdf").to_str().unwrap()), None);
}

#[test]
fn reveal_selects_a_name_that_is_not_utf8_by_its_own_bytes() {
    let dir = TestDir::new("shelf-reveal-exact");
    let file = dir.path().join(OsStr::from_bytes(b"col\xff"));
    std::fs::write(&file, "x").unwrap();
    let text = flea::bytename::path_text(&file).into_owned();
    assert_eq!(reveal_args(&text), selecting(file.as_os_str()));
    let forged = format!("{}/a\0", dir.path().display());
    assert_eq!(reveal_args(&forged), None, "a text that names no path is refused");
}

#[test]
fn a_uri_argument_carries_the_bytes_an_argument_list_cannot() {
    assert_eq!(exact_arg("file:///d/%63%6f%6c%ff"), "/d/col\u{fffd}\u{0}636f6cff");
    assert_eq!(exact_arg("/d/100%25.txt"), "/d/100%25.txt", "a plain path is never decoded");
}
