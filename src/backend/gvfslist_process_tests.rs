use super::*;
use crate::backend::testdir::TestDir;

const SHARE: &str = "/run/user/1000/gvfs/smb-share:server=x,share=y/dir";

#[test]
fn hidden_false_still_asks_gio_for_hidden_names() {
    let d = TestDir::new("gvfs-always-h");
    let fake = fake_gio(&d, "gio", "#!/bin/sh\ncase \" $* \" in *' -h '*) printf '%s\\n' 'smb://h/share/.hidden\t0\t(regular)\ttime::modified=1' 'smb://h/share/seen.txt\t1\t(regular)\ttime::modified=2';; *) exit 3;; esac\n");
    let (l, _) = list_via_gio(
        d.path().to_str().unwrap(),
        false,
        &fake,
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(
        l.len(),
        1,
        "gio sent the dotfile and the dot filter dropped it"
    );
    assert_eq!(l.name(0), "seen.txt");
}

#[test]
fn a_slow_stream_past_the_old_total_still_lists() {
    let d = TestDir::new("gvfs-slow");
    let fake = fake_gio(&d, "gio", "#!/bin/sh\nprintf '%s\\n' 'smb://h/share/a.txt\t3\t(regular)\ttime::modified=100'\nsleep 0.3\nprintf '%s\\n' 'smb://h/share/b.txt\t4\t(regular)\ttime::modified=200'\nsleep 0.3\nprintf '%s\\n' 'smb://h/share/c.txt\t5\t(regular)\ttime::modified=300'\n");
    let (l, _) = list_via_gio(
        d.path().to_str().unwrap(),
        false,
        &fake,
        Duration::from_millis(500),
    )
    .unwrap();
    assert_eq!(l.len(), 3, "progress, not total time, bounds the listing");
}

#[test]
fn a_gio_that_exits_1_falls_back() {
    let d = TestDir::new("gvfs-exit1");
    let fake = fake_gio(&d, "gio", "#!/bin/sh\nexit 1\n");
    let e = list_via_gio(SHARE, false, &fake, Duration::from_secs(5)).unwrap_err();
    assert!(matches!(e, GioListError::Exited { .. }), "expected an exit failure, got {}", e);
}

#[test]
fn a_gio_that_hangs_past_the_deadline_falls_back() {
    // One keeps its output open and trips the idle deadline, with no exit wait; the other closes it and lingers, tripping the exit deadline.
    for (body, exit_waits) in [
        ("#!/bin/sh\nsleep 30\n", false),
        ("#!/bin/sh\nexec >&-\nsleep 30\n", true),
    ] {
        let d = TestDir::new("gvfs-hang");
        let fake = fake_gio(&d, "gio", body);
        crate::backend::child::POLL_WAITS.with(|v| v.set(0));
        let t = Instant::now();
        let e = list_via_gio(SHARE, false, &fake, Duration::from_millis(200)).unwrap_err();
        assert!(matches!(e, GioListError::TimedOut), "expected a timeout, got {}", e);
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "the deadline must fire, not the sleep"
        );
        assert_eq!(
            crate::backend::child::POLL_WAITS.with(|v| v.get()) > 0,
            exit_waits,
            "which deadline fired: {}",
            body
        );
    }
}

#[test]
fn a_gio_exit_is_noticed_when_it_exits_rather_than_at_the_next_poll_boundary() {
    // One recv per chunk plus the one that sees EOF, then one blocking poll on the exit, whatever the sleep before the rows or the linger after them.
    let mut counts = Vec::with_capacity(4);
    for (sleep, linger) in [(0.02, 0.0), (0.12, 0.0), (0.0, 0.02), (0.0, 0.12)] {
        let d = TestDir::new("gvfs-exact-wait");
        // cat sends the heredoc in one write whatever /bin/sh's printf flushes, and exec >&- closes the output before the linger.
        let body = format!("#!/bin/sh\nsleep {sleep:.4}\ncat <<'ROWS'\nsmb://h/share/a.txt\t3\t(regular)\ttime::modified=100\nsmb://h/share/b.txt\t4\t(regular)\ttime::modified=200\nROWS\nexec >&-\nsleep {linger:.4}\n");
        let fake = fake_gio(&d, "gio", &body);
        RECV_WAITS.with(|v| v.set(0));
        crate::backend::child::POLL_WAITS.with(|v| v.set(0));
        let bytes = raw_output(SHARE, &fake, Duration::from_secs(5)).expect("fake gio");
        assert_eq!(
            String::from_utf8(bytes)
                .expect("fake gio is UTF-8")
                .lines()
                .count(),
            2,
            "the drain answered both rows"
        );
        counts.push((
            RECV_WAITS.with(|v| v.get()),
            crate::backend::child::POLL_WAITS.with(|v| v.get()),
        ));
    }
    assert_eq!(
        counts.as_slice(),
        &[(2, 1); 4],
        "one chunk plus EOF, then one exit wait, at every sleep and linger"
    );
}

#[test]
fn a_failed_exit_wait_names_its_os_error() {
    let d = TestDir::new("gvfs-waitfail");
    const EMFILE: i32 = 24;
    let fake = fake_gio(&d, "gio", "#!/bin/sh\nexec >&-\nsleep 30\n");
    crate::backend::child::test_fail_wait(Some(EMFILE));
    let e = raw_output(SHARE, &fake, Duration::from_secs(5)).unwrap_err();
    crate::backend::child::test_fail_wait(None);
    assert_eq!(
        e,
        format!(
            "gio wait failed: {}",
            std::io::Error::from_raw_os_error(EMFILE)
        ),
        "the failure names the OS error it got"
    );
}

#[test]
fn a_gio_that_prints_garbage_falls_back() {
    let d = TestDir::new("gvfs-garbage");
    let fake = fake_gio(&d, "gio", "#!/bin/sh\necho 'this is not a gio line'\n");
    let e = list_via_gio(SHARE, false, &fake, Duration::from_secs(5)).unwrap_err();
    assert!(matches!(e, GioListError::Unreadable(_)), "garbage must be a parse error, got {}", e);
}

#[test]
fn a_successful_gio_run_builds_the_listing_and_its_cache() {
    let d = TestDir::new("gvfs-success");
    let fake = fake_gio(&d, "gio", "#!/bin/sh\nprintf '%s\\n' 'smb://h/share/a.txt\t3\t(regular)\ttime::modified=100' 'smb://h/share/sub\t4096\t(directory)\ttime::modified=200' 'smb://h/share/l\t1\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=a.txt time::modified=300'\n");
    let (l, _) = list_via_gio(
        d.path().to_str().unwrap(),
        false,
        &fake,
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(l.len(), 3);
    assert_eq!((l.name(0), l.name(1), l.name(2)), ("a.txt", "sub", "l"));
    assert!(l.is_dir(1) && !l.is_dir(0) && !l.is_dir(2));
    assert!(
        l.spans[2].is_symlink(),
        "the symlink bit rides in the span like the readdir path"
    );
    let cached = l.gio_for(2).expect("every row is cached by offset");
    assert_eq!((cached.size, cached.mtime, cached.mode), (1, 300, 0o120777));
    assert_eq!(l.gio_target(cached.name_off), "a.txt");
    assert_eq!(l.gio_for(0).expect("file cached").size, 3);
}

#[test]
fn a_gio_run_reporting_unix_mode_caches_real_modes() {
    let d = TestDir::new("gvfs-unixmode");
    let fake = fake_gio(&d, "gio", "#!/bin/sh\nprintf '%s\\n' 'smb://h/share/plain.txt\t6\t(regular)\ttime::modified=100 unix::mode=33188' 'smb://h/share/l\t6\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=plain.txt time::modified=100 unix::mode=41471' 'smb://h/share/odd.txt\t6\t(regular)\ttime::modified=100 unix::mode=notanumber'\n");
    let (l, _) = list_via_gio(
        d.path().to_str().unwrap(),
        false,
        &fake,
        Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(
        l.gio_for(0).expect("file cached").mode,
        33188,
        "0644, not the 0700 fallback"
    );
    assert_eq!(
        l.gio_for(1).expect("link cached").mode,
        41471,
        "the link's own 0o120777"
    );
    assert!(
        l.spans[1].is_symlink(),
        "the symlink bit still rides in the span"
    );
    assert_eq!(
        l.gio_for(2).expect("odd row cached").mode,
        0o100700,
        "a garbled mode keeps the fallback"
    );
}
