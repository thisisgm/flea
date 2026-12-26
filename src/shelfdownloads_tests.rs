use super::*;
use crate::backend::testdir::TestDir;
use std::time::Duration;

// Every listing here reads the folder, as one with no cache to read does; the cache has cases of its own below.
fn listed(dir: &Path, count: usize) -> Vec<Download> {
    newest_in(dir, count, Path::new("/dev/null/no-cache"), SystemTime::now())
}

fn scans() -> usize {
    SCANS.with(|scans| scans.replace(0))
}

// A poll of a folder that has been still for a while, which is when its answer is kept. The clock given is
// ahead of the disk's, so the wait is what puts this folder's next change in a tick of its own.
fn poll(dir: &Path, count: usize, held: &Path) -> Vec<String> {
    let later = SystemTime::now() + Duration::from_secs(60);
    let found = newest_in(dir, count, held, later);
    std::thread::sleep(Duration::from_millis(20));
    found.iter().filter_map(|d| d.path.rsplit('/').next()).map(String::from).collect()
}

fn dated(dir: &Path, name: &str, seconds: u64) {
    let file = fs::File::options().write(true).open(dir.join(name)).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
}

// Twenty files, f19 the newest, in a folder of their own beside the cache.
fn twenty(tag: &str) -> (TestDir, PathBuf, PathBuf) {
    let root = TestDir::new(tag);
    let dir = root.dir("incoming");
    for i in 0..20 {
        fs::write(dir.join(format!("f{i:02}")), "x").unwrap();
        dated(&dir, &format!("f{i:02}"), 1000 + i);
    }
    let held = root.path().join("run/shelf-downloads");
    scans();
    (root, dir, held)
}

#[test]
fn downloads_lists_regular_files_newest_first_and_caps_at_the_shared_ceiling() {
    let dir = TestDir::new("shelf-downloads");
    dir.file("old.txt", "old");
    dir.file("newest.zip", "newest");
    dir.file("middle.bin", "middle");
    std::fs::create_dir(dir.path().join("folder")).unwrap();
    dir.file(".hidden", "hidden");
    let now = std::time::SystemTime::now();
    for (name, seconds_ago) in [("old.txt", 30), ("middle.bin", 20), ("newest.zip", 10)] {
        let stamp = now - std::time::Duration::from_secs(seconds_ago);
        std::fs::File::options()
            .write(true)
            .open(dir.path().join(name))
            .unwrap()
            .set_modified(stamp)
            .unwrap();
    }
    let found = listed(dir.path(), 99);
    let names: Vec<&str> = found
        .iter()
        .map(|d| d.path.rsplit('/').next().unwrap_or(&d.path))
        .collect();
    assert_eq!(
        names,
        vec!["newest.zip", "middle.bin", "old.txt"],
        "regular files only, newest first"
    );
    let capped = listed(dir.path(), 2);
    assert_eq!(capped.len(), 2, "the Show count is the cut");
}

#[test]
fn a_missing_download_folder_is_an_empty_section_rather_than_an_error() {
    assert!(listed(Path::new("/definitely/not/here/flea-downloads"), 3).is_empty());
}

#[test]
fn the_download_folder_prefers_the_environment_then_user_dirs_then_home() {
    let config = "XDG_DOWNLOAD_DIR=\"$HOME/Media/Incoming\"\n";
    assert_eq!(
        resolve_download(Some("/fast/place"), "/home/gm", config),
        PathBuf::from("/fast/place")
    );
    assert_eq!(
        resolve_download(None, "/home/gm", config),
        PathBuf::from("/home/gm/Media/Incoming")
    );
    assert_eq!(
        resolve_download(None, "/home/gm", ""),
        PathBuf::from("/home/gm/Downloads")
    );
    assert_eq!(
        resolve_download(Some("  "), "/home/gm", ""),
        PathBuf::from("/home/gm/Downloads")
    );
}

#[test]
fn downloads_never_exceed_the_shared_six_file_ceiling() {
    let dir = TestDir::new("shelf-downloads-cap");
    for i in 0..8 {
        dir.file(&format!("file-{i}.bin"), "x");
    }
    assert_eq!(listed(dir.path(), 99).len(), 6, "the section shares the captures ceiling");
}

#[test]
fn a_show_count_of_none_lists_nothing() {
    let dir = TestDir::new("shelf-downloads-none");
    dir.file("one.txt", "x");
    assert!(listed(dir.path(), 0).is_empty());
}

#[test]
fn a_name_that_is_not_utf8_is_listed_as_its_exact_text() {
    let dir = TestDir::new("shelf-downloads-exact");
    let file = dir.path().join(OsStr::from_bytes(b"col\xff"));
    fs::write(&file, "x").unwrap();
    let found = listed(dir.path(), 3);
    assert_eq!(found.len(), 1);
    assert_eq!(flea::bytename::text_path(&found[0].path), file, "the row names the file itself");
}

#[test]
fn a_name_with_a_line_break_never_writes_a_row_of_its_own() {
    let dir = TestDir::new("shelf-downloads-break");
    dir.file("plain.txt", "x");
    for name in ["a\n9 forged", "b\rforged"] {
        fs::write(dir.path().join(name), "x").unwrap();
    }
    let found = listed(dir.path(), 6);
    let names: Vec<&str> = found.iter().filter_map(|d| d.path.rsplit('/').next()).collect();
    assert_eq!(names, vec!["plain.txt"]);
}

#[test]
fn only_the_rows_that_can_be_drawn_are_ever_held() {
    let mut best = Vec::with_capacity(4);
    for i in 0..1000u64 {
        // Out of order on purpose: 7919 is prime, so every stamp below 1000 comes once.
        keep_newest(&mut best, 3, i * 7919 % 1000, OsString::from(format!("f{i}")));
        assert!(best.len() <= 3);
    }
    assert_eq!(best.iter().map(|(at, _)| *at).collect::<Vec<_>>(), vec![999, 998, 997]);
    assert_eq!(best.capacity(), 4, "a folder of any size costs the same memory");
    for name in ["c", "a", "b", "d"] {
        keep_newest(&mut best, 3, 2000, OsString::from(name));
    }
    assert_eq!(best.iter().map(|(_, name)| name.to_str().unwrap()).collect::<Vec<_>>(), vec!["a", "b", "c"], "one stamp falls back to the name");
}

#[test]
fn a_folder_that_has_not_changed_is_never_read_again() {
    let (_root, dir, held) = twenty("shelf-downloads-still");
    let first = poll(&dir, 3, &held);
    assert_eq!(first, ["f19", "f18", "f17"]);
    assert_eq!(scans(), 1);
    for _ in 0..5 {
        assert_eq!(poll(&dir, 3, &held), first);
    }
    assert_eq!(poll(&dir, 6, &held).len(), 6, "a larger Show count is already there");
    assert_eq!(scans(), 0, "only the folder and its six kept rows were looked at");
    assert_eq!(fs::read_to_string(&held).unwrap().lines().count(), 9, "whatever the folder holds");
}

#[test]
fn a_file_that_arrives_leaves_or_is_renamed_shows_on_the_next_poll() {
    let (_root, dir, held) = twenty("shelf-downloads-changed");
    poll(&dir, 3, &held);
    fs::write(dir.join("new.part"), "x").unwrap();
    assert_eq!(poll(&dir, 3, &held), ["new.part", "f19", "f18"]);
    fs::rename(dir.join("new.part"), dir.join("new.zip")).unwrap();
    assert_eq!(poll(&dir, 3, &held), ["new.zip", "f19", "f18"]);
    fs::remove_file(dir.join("new.zip")).unwrap();
    assert_eq!(poll(&dir, 3, &held), ["f19", "f18", "f17"]);
    assert_eq!(scans(), 4, "each change is one read");
    fs::write(dir.join("other"), "y").unwrap();
    dated(&dir, "other", 5000);
    fs::rename(dir.join("other"), dir.join("f18")).unwrap();
    assert_eq!(poll(&dir, 3, &held), ["f18", "f19", "f17"], "a file replaced in place is the new one");
}

#[test]
fn a_kept_file_that_is_written_moves_up_and_one_that_goes_back_in_time_is_looked_up_again() {
    let (_root, dir, held) = twenty("shelf-downloads-written");
    poll(&dir, 3, &held);
    scans();
    dated(&dir, "f15", 4000);
    assert_eq!(poll(&dir, 3, &held), ["f15", "f19", "f18"], "a download still being written is the newest");
    assert_eq!(scans(), 0);
    dated(&dir, "f19", 1);
    assert_eq!(poll(&dir, 6, &held), ["f15", "f18", "f17", "f16", "f14", "f13"], "a file that was not kept takes its place");
    assert_eq!(scans(), 1);
}

#[test]
fn a_cache_that_is_missing_damaged_or_about_another_folder_is_read_past() {
    let (root, dir, held) = twenty("shelf-downloads-damaged");
    let want = poll(&dir, 3, &held);
    let whole = fs::read_to_string(&held).unwrap();
    let rows = whole.lines().nth(2).unwrap();
    let forged = whole.replace(rows, &rows.replace("f19", "../run/shelf-downloads"));
    for bad in ["", "not a cache", &whole[..whole.len() - 4], &whole.replace(" 1019 ", " x "), &whole.replacen(" 1", "", 1), &forged] {
        fs::write(&held, bad).unwrap();
        scans();
        assert_eq!(poll(&dir, 3, &held), want, "{bad:?}");
        assert!(scans() == 1, "{bad:?} was believed");
    }
    fs::write(&held, [0xff, 0xfe]).unwrap();
    assert_eq!(poll(&dir, 3, &held), want);
    let elsewhere = root.dir("elsewhere");
    assert!(poll(&elsewhere, 3, &held).is_empty(), "one folder's answer is never another's");
    let link = root.path().join("run/link");
    std::os::unix::fs::symlink(&held, &link).unwrap();
    scans();
    assert_eq!(poll(&dir, 3, &link), want);
    assert_eq!(scans(), 1, "a link in its place is not followed");
    assert_eq!(poll(&dir, 3, Path::new("/dev/null/no-cache")), want, "and nowhere to keep one is still an answer");
}

#[test]
fn a_folder_that_has_only_just_changed_is_not_kept_yet() {
    let (_root, dir, held) = twenty("shelf-downloads-fresh");
    assert_eq!(newest_in(&dir, 3, &held, SystemTime::now()).len(), 3);
    assert!(!held.exists(), "a second file in the same clock tick would go unseen");
}

#[test]
fn a_kept_name_that_is_not_utf8_comes_back_as_its_own_bytes() {
    let (_root, dir, held) = twenty("shelf-downloads-kept-exact");
    let file = dir.join(OsStr::from_bytes(b"col\xff"));
    fs::write(&file, "x").unwrap();
    poll(&dir, 1, &held);
    scans();
    let later = SystemTime::now() + Duration::from_secs(60);
    let kept = newest_in(&dir, 1, &held, later);
    assert_eq!((flea::bytename::text_path(&kept[0].path).into_owned(), scans()), (file, 0));
}
