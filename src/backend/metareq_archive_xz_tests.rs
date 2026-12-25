use super::*;
use crate::backend::archive::xz::{strip_program, USE_COMPRESS_PROGRAM};
use crate::backend::testdir::TestDir;
use std::process::Command;
use std::time::{Duration, Instant};

// The listing argv of this box's bsdtar, reading through `program` in place of xz; None where bsdtar is missing.
fn listing_through(program: &str, archive: &Path) -> Option<(Vec<String>, ListSpec)> {
    let (mut argv, spec) = Formats::probe().with_xz(None).list_argv(archive)?;
    let at = argv.iter().position(|arg| arg == "-f")?;
    argv.splice(at..at, [USE_COMPRESS_PROGRAM.to_string(), program.to_string()]);
    Some((argv, spec))
}

#[test]
fn a_quiet_reader_the_watchdog_killed_is_a_timeout_and_never_read_again() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let d = TestDir::new("xz-quiet");
    let archive = d.file("quiet.tar.xz", "never read");
    let Some((argv, spec)) = listing_through("sleep 30", &archive) else { return };
    assert!(strip_program(&argv).is_some(), "a second read must be possible: {argv:?}");
    let started = Instant::now();
    let (contents, spawns) = count_jail_spawns(|| list_jailed(&archive, &argv, &spec));
    assert!(started.elapsed() >= Duration::from_millis(ARCHIVE_READ_MS), "the reader stopped before the watchdog fired");
    assert!(contents.failed);
    assert_eq!(spawns, 1, "a listing that ran out of time must not start a second one");
}

#[test]
fn a_reader_that_fails_in_time_gives_bsdtar_one_read_alone() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let d = TestDir::new("xz-fails");
    std::fs::write(d.dir("src").join("a.txt"), b"hello").unwrap();
    let archive = d.join("a.tar.xz");
    let Some((argv, spec)) = listing_through("false", &archive) else { return };
    assert!(Command::new("bsdtar").arg("-cJf").arg(&archive).arg("-C").arg(d.join("src")).arg("a.txt").status().unwrap().success());
    let (contents, spawns) = count_jail_spawns(|| list_jailed(&archive, &argv, &spec));
    assert_eq!((contents.failed, contents.entries, spawns), (false, 1, 2));
}

#[test]
fn a_watchdog_says_that_it_fired() {
    let (fired, seen) = std::sync::mpsc::channel();
    let watchdog = Watchdog::start(Duration::ZERO, move || {
        let _ = fired.send(());
    });
    seen.recv_timeout(Duration::from_secs(30)).expect("a watchdog without a budget fires");
    assert!(watchdog.disarm());
}
