use super::*;
use crate::backend::testdir::TestDir;

// Every name the search tries is taken, so the answer says no temporary folder could be made.
#[test]
fn a_work_folder_that_cannot_be_made_says_so_in_plain_words() {
    let d = TestDir::new("archworkfull");
    std::fs::create_dir(d.join(&format!("{}full-{}-7", WORK_PREFIX, std::process::id()))).expect("a taken name");
    let error = Work::numbered(d.path(), "full", || 7).err().expect("every name is taken");
    assert_eq!(error.msg, "a temporary folder could not be made beside the destination");
}

// An empty PATH holds no bwrap, so both runners answer before any child starts; the child process keeps PATH off the other tests.
#[test]
fn a_missing_sandbox_names_the_package_to_install() {
    if std::env::var_os("FLEA_SANDBOX_MISSING_CHILD").is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "backend::archivework::text_tests::a_missing_sandbox_names_the_package_to_install"])
            .env("PATH", "").env("FLEA_SANDBOX_MISSING_CHILD", "1").output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"), "the isolated missing-sandbox check did not run");
        return;
    }
    let d = TestDir::new("archnosandbox");
    let mut work = Work::new(d.path(), "arc").expect("work");
    let inner = vec!["/usr/bin/true".to_string()];
    let cancel = AtomicBool::new(false);
    let plain = run_boxed_cancellable("archive", inner.clone(), d.path(), &mut work, &cancel).unwrap_err();
    assert_eq!(plain.msg, "the sandbox is unavailable: bubblewrap or prlimit is not installed");
    let password = crate::backend::archivepass::run_boxed_cancellable_password("archive", "out.7z", inner, d.path(), &mut work, None, &cancel).unwrap_err();
    assert_eq!(password.msg, "the sandbox is unavailable: bubblewrap or prlimit is not installed");
}

// Loop 5: the folder is never open to another user, not even for the instant a later chmod would leave.
#[test]
fn a_work_folder_is_owner_only_from_its_creation_and_its_name_cannot_be_guessed() {
    use std::os::unix::fs::PermissionsExt;
    let d = TestDir::new("archworkmode");
    let (one, two) = (Work::new(d.path(), "arc").expect("one"), Work::new(d.path(), "arc").expect("two"));
    for work in [&one, &two] {
        assert_eq!(work.dir.metadata().unwrap().permissions().mode() & 0o7777, 0o700);
    }
    let number = |work: &Work| work.dir.to_string_lossy().rsplit('-').next().unwrap().parse::<u64>().unwrap();
    assert!(number(&one).abs_diff(number(&two)) > 1, "the next name does not follow from the last");
}

// Loop 5: a tool that writes diagnostics without end costs a fixed amount, and the lines a sentence is read from survive.
#[test]
fn a_flood_of_diagnostics_is_bounded_and_keeps_its_first_and_last_lines() {
    let flood = "noise line\n".repeat(400_000);
    let text = super::ends::read_ends(format!("blocked/child: Not a directory\n{flood}bsdtar: Error exit delayed from previous errors.\n").as_bytes());
    assert!(text.len() <= super::ends::STDERR_HEAD + super::ends::STDERR_TAIL, "{} bytes were kept", text.len());
    assert!(text.lines().all(|line| line == "noise line" || line.contains("child") || line.contains("delayed")), "no line is cut in half");
    let failed = std::process::Command::new("false").status().unwrap();
    assert_eq!(failure_message("archive", &failed, &text), "blocked/child: Not a directory");
    assert_eq!(super::ends::read_ends(&b"one\ntwo"[..]), "one\ntwo", "a short report is kept as it came");
    assert_eq!(super::ends::read_ends(&b"caf\xe9 failed\n"[..]), "caf\u{fffd} failed\n", "a name that is not UTF-8 does not lose the report");
}

#[test]
fn l8_a_tool_that_floods_stderr_drains_whole_and_keeps_a_bounded_message() {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "head -c 4194304 /dev/zero | tr '\\0' x >&2"])
        .stderr(std::process::Stdio::piped()).spawn().unwrap();
    let reader = spawn_stderr_reader(child.stderr.take());
    assert!(child.wait().unwrap().success());
    // One endless line has no first part worth keeping, so only its last part stays.
    assert_eq!(reader.join().unwrap().len(), super::ends::STDERR_TAIL);
}
