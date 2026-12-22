use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;

const UMASK_CHILD_TEST: &str = "backend::pasteimage::paste_tests::a_paste_under_umask_077_child";
const UMASK_CHILD_DEST: &str = "FLEA_PASTE_UMASK_DEST";

const STAGE_CHILD_TEST: &str = "backend::pasteimage::paste_tests::a_taken_staging_name_child";
const STAGE_CHILD_DEST: &str = "FLEA_PASTE_STAGE_DEST";

// Runs one test of this file in a process of its own, and gives back whether it passed there.
fn child_test(name: &str, dest_key: &str, dest: &Path) -> std::process::Command {
    let mut child = std::process::Command::new(std::env::current_exe().expect("the test binary"));
    child
        .args(["--exact", name, "--nocapture"])
        .env(dest_key, dest);
    child
}

fn assert_child_passed(name: &str, mut child: std::process::Command) {
    let result = child.output().expect("the child test runs");
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains(&format!("test {name} ... ok")),
        "child test: {stdout}"
    );
}

// The child half: this process has pasted nothing yet, so its first staging names are known and taken.
#[test]
fn a_taken_staging_name_child() {
    let Some(dest) = std::env::var_os(STAGE_CHILD_DEST).map(PathBuf::from) else {
        return;
    };
    let taken = |n: u32| dest.join(format!(".flea-private-{}-{n}", std::process::id()));
    std::fs::write(taken(0), "sentinel").unwrap();
    std::os::unix::fs::symlink("nowhere", taken(1)).unwrap();
    let argv = ["sh", "-c", "printf 'PNGDATA'"].map(str::to_string);
    let (line, _) = execute(&dest, "a.png", &argv);
    assert!(
        line.contains(r#""t":"made""#),
        "a paste answers made, got {line}"
    );
    assert_eq!(std::fs::read(dest.join("a.png")).unwrap(), b"PNGDATA");
    assert_eq!(std::fs::read(taken(0)).unwrap(), b"sentinel");
    assert_eq!(std::fs::read_link(taken(1)).unwrap(), Path::new("nowhere"));
    assert!(
        taken(2).symlink_metadata().is_err(),
        "the paste's own temp is gone"
    );
}

#[test]
fn a_paste_steps_over_a_staging_name_it_did_not_create() {
    let d = TestDir::new("pasteimage-othertemp");
    let dest = d.dir("dest");
    assert_child_passed(
        STAGE_CHILD_TEST,
        child_test(STAGE_CHILD_TEST, STAGE_CHILD_DEST, &dest),
    );
}

// The child half of the umask test: it pastes only when the parent names a destination.
#[test]
fn a_paste_under_umask_077_child() {
    let Some(dest) = std::env::var_os(UMASK_CHILD_DEST) else {
        return;
    };
    let argv = [
        "sh".to_string(),
        "-c".to_string(),
        "printf 'PNGDATA'".to_string(),
    ];
    let (line, _) = execute(std::path::Path::new(&dest), "a.png", &argv);
    assert!(
        line.contains(r#""t":"made""#),
        "a paste answers made, got {}",
        line
    );
}

// A paste takes the umask mode (0600 under 077, not a chmod'd 0644); the umask is process-wide, so the paste runs in a child test with its own.
#[test]
fn a_paste_takes_the_umask_mode() {
    let d = TestDir::new("pasteimage-umask");
    let dest = d.dir("dest");
    let mut child = child_test(UMASK_CHILD_TEST, UMASK_CHILD_DEST, &dest);
    // SAFETY: the pre-exec hook only sets the child process's umask.
    unsafe {
        child.pre_exec(|| {
            libc::umask(0o077);
            Ok(())
        });
    }
    assert_child_passed(UMASK_CHILD_TEST, child);
    let mode = dest
        .join("a.png")
        .symlink_metadata()
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "a paste under umask 077 lands 0600");
}

// The free name is chosen on the paste thread after the clipboard answers: a name taken meanwhile lands beside it.
#[test]
fn the_free_name_is_chosen_on_the_paste_thread() {
    let d = TestDir::new("pasteimage-racename");
    let dest = d.dir("dest");
    let gate = dest.join("gate");
    assert!(std::process::Command::new("mkfifo")
        .arg(&gate)
        .status()
        .expect("mkfifo")
        .success());
    let script = format!("cat '{}' > /dev/null; printf 'PNGDATA'", gate.display());
    let argv = vec!["sh".to_string(), "-c".to_string(), script];
    let held = dest.clone();
    let worker = std::thread::spawn(move || execute(&held, "a.png", &argv));
    // Opening the gate for writing blocks until the clipboard child holds it open for reading.
    let writer = std::fs::OpenOptions::new()
        .write(true)
        .open(&gate)
        .expect("the paste holds the gate");
    std::fs::write(dest.join("a.png"), "taken").unwrap();
    drop(writer);
    let (line, _) = worker.join().expect("the paste thread");
    assert!(
        line.contains("a (2).png"),
        "the taken name lands beside it, got {}",
        line
    );
    assert_eq!(std::fs::read(dest.join("a (2).png")).unwrap(), b"PNGDATA");
}

// An image past the cap broke the reader and killed the pipe, so the writer's failure still answers too large.
#[test]
fn an_oversize_image_is_too_large_even_when_the_writer_dies() {
    let argv = [
        "sh".to_string(),
        "-c".to_string(),
        "head -c 280000000 /dev/zero; exit 1".to_string(),
    ];
    assert_eq!(
        read_paste(&argv, PASTE_TIMEOUT),
        Err("the clipboard image is too large to paste".to_string())
    );
}

// A failed clipboard with little output is an empty clipboard, not a large image.
#[test]
fn a_failed_clipboard_with_little_output_is_nothing_to_paste() {
    let argv = [
        "sh".to_string(),
        "-c".to_string(),
        "printf 'x'; exit 3".to_string(),
    ];
    assert_eq!(read_paste(&argv, PASTE_TIMEOUT), Ok(Vec::new()));
}

#[test]
fn bad_names_are_refused_before_anything_runs() {
    let d = TestDir::new("pasteimage-names");
    let dest = d.dir("dest");
    for bad in ["", ".", "..", "a/b", "a\0b"] {
        assert!(
            valid_name(bad, &dest).is_none(),
            "{:?} is not a file name",
            bad
        );
    }
    assert!(valid_name("Pasted image 2026-09-23 at 10.14.32.png", &dest).is_some());
}

#[test]
fn a_second_paste_in_the_same_second_lands_beside_the_first() {
    let d = TestDir::new("pasteimage-unique");
    let dest = d.dir("dest");
    std::fs::write(dest.join("a.png"), "taken").unwrap();
    assert_eq!(unique(&dest, "a.png"), "a (2).png");
    assert_eq!(unique(&dest, "b.png"), "b.png");
    assert_eq!(unique(&dest, "a"), "a");
}

#[test]
fn an_image_on_the_clipboard_lands_as_a_named_file() {
    let d = TestDir::new("pasteimage-lands");
    let dest = d.dir("dest");
    let leaf = "Pasted image 2026-09-23 at 10.14.32.png".to_string();
    let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
    let escapes: String = png.iter().map(|b| format!("\\{:03o}", b)).collect();
    let script = format!("printf '{}'", escapes);
    let (line, entry) = execute(&dest, &leaf, &["sh".to_string(), "-c".to_string(), script]);
    assert!(
        line.contains(r#""t":"made""#),
        "a paste answers made, got {}",
        line
    );
    assert!(
        line.contains("Pasted image 2026-09-23 at 10.14.32.png"),
        "got {}",
        line
    );
    assert_eq!(std::fs::read(dest.join(&leaf)).unwrap(), png);
    assert!(entry.is_some(), "a paste journals its file so z undoes it");
    let left = std::fs::read_dir(&dest).unwrap().count();
    assert_eq!(left, 1, "the staging folder is gone");
}

#[test]
fn an_empty_clipboard_is_a_code_not_a_file() {
    let d = TestDir::new("pasteimage-empty");
    let dest = d.dir("dest");
    let (line, entry) = execute(&dest, "a.png", &["true".to_string()]);
    assert!(
        line.contains(r#""code":"emptyclipboard""#),
        "the empty clipboard rides a code, got {}",
        line
    );
    assert!(
        !line.contains("y copies"),
        "the sentence has one copy, in the UI: {}",
        line
    );
    assert!(entry.is_none());
    assert!(
        std::fs::symlink_metadata(dest.join("a.png")).is_err(),
        "nothing was written"
    );
}

#[test]
fn a_failing_tool_reads_as_the_empty_clipboard() {
    let d = TestDir::new("pasteimage-failing");
    let dest = d.dir("dest");
    let argv = [
        "sh".to_string(),
        "-c".to_string(),
        "printf PNGDATA; exit 1".to_string(),
    ];
    let (line, entry) = execute(&dest, "a.png", &argv);
    assert!(
        line.contains(r#""code":"emptyclipboard""#),
        "a non-zero exit rides the empty code even with bytes, got {}",
        line
    );
    assert!(entry.is_none());
    assert!(
        std::fs::symlink_metadata(dest.join("a.png")).is_err(),
        "nothing was written"
    );
}

#[test]
fn a_missing_tool_names_itself() {
    let d = TestDir::new("pasteimage-notool");
    let dest = d.dir("dest");
    let (line, _) = execute(
        &dest,
        "a.png",
        &["flea-definitely-not-a-program".to_string()],
    );
    assert!(
        line.contains("wl-clipboard is not installed"),
        "got {}",
        line
    );
}

#[test]
fn a_wayland_clipboard_wins_then_yields_to_xclip_or_the_native_reader() {
    let fixture = TestDir::new("pasteimage-readers");
    let both = fixture.dir("both");
    fixture.script(
        "both/wl-paste",
        "#!/bin/sh\n[ \"$*\" = '--type image/png' ] && printf wayland\n",
    );
    fixture.script(
        "both/xclip",
        "#!/bin/sh\n[ \"$*\" = '-selection clipboard -t image/png -o' ] && printf x11\n",
    );
    let x11_only = fixture.dir("x11-only");
    fixture.script("x11-only/xclip", "#!/bin/sh\nprintf x11\n");
    let empty_wayland = fixture.dir("empty-wayland");
    fixture.script("empty-wayland/wl-paste", "#!/bin/sh\nexit 1\n");
    fixture.script("empty-wayland/xclip", "#!/bin/sh\nprintf x11\n");
    let wayland = Some(OsStr::new("wayland-1"));
    let display = Some(OsStr::new(":99"));
    let native = || Ok(b"native".to_vec());

    let read = |path: &Path| {
        read_clipboard(
            wayland,
            display,
            Some(path.as_os_str()),
            PASTE_TIMEOUT,
            native,
        )
        .unwrap()
    };
    assert_eq!(read(&both), b"wayland");
    assert_eq!(read(&x11_only), b"x11");
    assert_eq!(read(&empty_wayland), b"x11");
    assert_eq!(read(fixture.path()), b"native");
    assert_eq!(
        read_clipboard(None, display, Some(both.as_os_str()), PASTE_TIMEOUT, native).unwrap(),
        b"native"
    );
    let refused = || Err(PngReadError::Unavailable("X11 connection failed".into()));
    assert_eq!(
        read_clipboard(
            None,
            display,
            Some(both.as_os_str()),
            PASTE_TIMEOUT,
            refused
        )
        .unwrap(),
        b"x11"
    );
    assert_eq!(
        read_clipboard(None, display, None, PASTE_TIMEOUT, refused).unwrap_err(),
        "X11 connection failed"
    );
    assert!(read_clipboard(wayland, None, None, PASTE_TIMEOUT, native)
        .unwrap_err()
        .contains(WAYLAND_PACKAGE));
    assert!(read_clipboard(None, None, None, PASTE_TIMEOUT, native)
        .unwrap_err()
        .contains("no Wayland or X11 display"));
}

#[test]
fn native_x11_size_and_timeout_errors_skip_xclip() {
    let fixture = TestDir::new("pasteimage-x11-limits");
    fixture.script("xclip", "#!/bin/sh\nprintf fallback > \"$0.ran\"\n");
    for (error, message) in [
        (
            PngReadError::TooLarge,
            "the clipboard image is too large to paste",
        ),
        (PngReadError::Timeout, "the clipboard did not answer"),
    ] {
        assert_eq!(
            read_clipboard(
                None,
                Some(OsStr::new(":0")),
                Some(fixture.path().as_os_str()),
                PASTE_TIMEOUT,
                || Err(error),
            )
            .unwrap_err(),
            message
        );
        assert!(!fixture.join("xclip.ran").exists());
    }
}
