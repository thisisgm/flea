use super::*;
use crate::backend::testdir::TestDir;
use std::process::Command;

#[test]
fn mixed_display_xclip_timeout_kills_an_inherited_pipe_writer() {
    const CHILD: &str = "FLEA_TEST_XCLIP_INHERITED_PIPE";
    let Some(root) = std::env::var_os(CHILD) else {
        let fixture = TestDir::new("pasteimage-xclip-inherited-pipe");
        fixture.script(
            "xclip",
            r#"#!/bin/sh
[ "$*" = '-selection clipboard -t image/png -o' ] || exit 2
/usr/bin/sleep 4 &
printf '%s %s\n' "$$" "$!" > "$0.pids"
exit 0
"#,
        );
        let (_, module) = module_path!().split_once("::").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(format!(
                "{module}::mixed_display_xclip_timeout_kills_an_inherited_pipe_writer"
            ))
            .env(CHILD, fixture.path())
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    let root = Path::new(&root);
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    // SAFETY: This isolated test process adopts the fixture's orphan so it can check its exit status.
    assert_eq!(
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) },
        0
    );
    let count = |path| std::fs::read_dir(path).unwrap().count();
    let before = (count("/proc/self/fd"), count("/proc/self/task"));
    let start = Instant::now();
    let error = read_clipboard(
        Some(OsStr::new("wayland-1")),
        Some(OsStr::new(":99")),
        Some(root.as_os_str()),
        Duration::from_millis(400),
        || panic!("mixed display should use the xclip helper"),
    )
    .unwrap_err();
    assert_eq!(error, "the clipboard did not answer");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!((count("/proc/self/fd"), count("/proc/self/task")), before);

    let pids = std::fs::read_to_string(root.join("xclip.pids")).unwrap();
    let mut pids = pids
        .split_whitespace()
        .map(|pid| pid.parse::<i32>().unwrap());
    let helper = pids.next().unwrap();
    let writer = pids.next().unwrap();
    let mut status = 0;
    // SAFETY: Both IDs came from the fixture, and status points to initialized writable memory.
    assert_eq!(
        unsafe { libc::waitpid(helper, &mut status, libc::WNOHANG) },
        -1
    );
    assert_eq!(
        io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        // SAFETY: The isolated subreaper owns the orphan after its parent exits.
        let reaped = unsafe { libc::waitpid(writer, &mut status, libc::WNOHANG) };
        if reaped == writer {
            break;
        }
        assert_eq!(reaped, 0);
        assert!(Instant::now() < deadline, "inherited pipe writer survived");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(libc::WIFSIGNALED(status));
    assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
}
