use super::icon::{
    apply_route_a, apply_route_b, desktop_entry_icon, is_valid_icon, resolve_replaced_icon,
    DESKTOP_BASE_MAX, ICON_MARK,
};
use super::icon_tests::{IconFixture, PACKAGED_FLEA, STANDALONE_FLEA};
use super::*;
use crate::backend::fifotest::{mkfifo, within};
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;
use std::sync::{Arc, Barrier};
use std::thread;

fn pad_to_exact(base: &str, target_len: usize) -> String {
    assert!(base.len() < target_len);
    let need = target_len - base.len();
    assert!(need >= 2);
    let mut out = String::with_capacity(target_len);
    out.push_str(base);
    out.push('#');
    for _ in 0..(need - 2) {
        out.push('x');
    }
    out.push('\n');
    assert_eq!(out.len(), target_len);
    out
}

fn lock_dir_exclusive(dir: &Path) -> File {
    let file = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)
        .unwrap();
    file.lock().unwrap();
    file
}

fn drain_dir_lock(dir: &Path) {
    let _guard = lock_dir_exclusive(dir);
}

fn wait_for_dir_locked(dir: &Path) {
    let probe = File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(dir)
        .unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        match probe.try_lock() {
            Ok(()) => {
                let _ = probe.unlock();
                assert!(
                    Instant::now() < limit,
                    "timed out waiting for lock on {dir:?}"
                );
                thread::sleep(Duration::from_millis(5));
            }
            Err(fs::TryLockError::WouldBlock) => return,
            Err(fs::TryLockError::Error(err)) => panic!("probe lock failed: {err}"),
        }
    }
}

#[test]
fn unicode_controls_line_separators_and_utf8_byte_limits_are_rejected() {
    for bad in [
        "alpha\u{0085}beta",
        "alpha\u{2028}beta",
        "alpha\u{2029}beta",
        "alpha\u{009f}beta",
        "folio\u{0085}",
        "\u{2028}folio",
        &"é".repeat(129),
    ] {
        assert!(!is_valid_icon(bad), "should reject {bad:?}");
        assert!(apply_route_a(PACKAGED_FLEA, bad).is_none());
        assert!(apply_route_b(STANDALONE_FLEA, bad).is_none());
        let entry = format!("[Desktop Entry]\nIcon={bad}\n");
        assert!(desktop_entry_icon(&entry).is_none(), "entry {bad:?}");
    }
    let exact_256 = "é".repeat(128);
    assert_eq!(exact_256.len(), 256);
    assert!(is_valid_icon(&exact_256));
    assert_eq!(
        desktop_entry_icon(&format!("[Desktop Entry]\nIcon={exact_256}\n")),
        Some(exact_256.as_str())
    );
}

#[test]
fn shadowed_user_entry_stops_resolution_on_missing_or_invalid_icon() {
    let f = IconFixture::new("folio\n");
    f.write_rel(
        "sys-data/applications/folio.desktop",
        "[Desktop Entry]\nType=Application\nIcon=custom-folder\n",
    );
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "custom-folder");

    // User entry without Icon= shadows system entry and falls back to dock_id.
    f.write_rel(
        "data-home/applications/folio.desktop",
        "[Desktop Entry]\nType=Application\nName=User Folio\n",
    );
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folio");

    // User entry with rejected/control Icon= also stops without reading system entry.
    for invalid in ["bad\x07icon", "alpha\u{0085}beta", "alpha\u{2028}beta"] {
        f.write_rel(
            "data-home/applications/folio.desktop",
            &format!("[Desktop Entry]\nType=Application\nIcon={invalid}\n"),
        );
        assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folio");
    }
}

#[test]
fn padded_65536_byte_base_supports_claim_repeat_and_exact_undo_for_both_routes() {
    // Route A: 65536-byte packaged desktop entry.
    let f_a = IconFixture::new("folio\nchrome\n");
    let padded_a = pad_to_exact(PACKAGED_FLEA, DESKTOP_BASE_MAX as usize);
    f_a.seed_packaged(&padded_a);
    let out_a = f_a.claim().unwrap();
    assert_eq!(
        out_a,
        "dock: com.thisisgm.flea pinned in place of folio (icon: folio)"
    );
    let written_a = fs::read_to_string(f_a.target()).unwrap();
    assert!(written_a.len() > DESKTOP_BASE_MAX as usize);
    assert!(written_a.starts_with(&format!("{MARK}\n")));
    assert_eq!(f_a.claim().unwrap(), ALREADY_PINNED);
    let rel_a = f_a.release().unwrap();
    assert!(rel_a.contains("removed desktop icon override"), "{rel_a}");
    assert!(!f_a.target().exists());

    // Route B: 65536-byte standalone desktop entry.
    let f_b = IconFixture::new("folio\nchrome\n");
    let padded_b = pad_to_exact(STANDALONE_FLEA, DESKTOP_BASE_MAX as usize);
    f_b.seed_standalone(&padded_b);
    let out_b = f_b.claim().unwrap();
    assert_eq!(
        out_b,
        "dock: com.thisisgm.flea pinned in place of folio (icon: folio)"
    );
    let written_b = fs::read_to_string(f_b.target()).unwrap();
    assert!(written_b.len() > DESKTOP_BASE_MAX as usize);
    assert!(written_b.contains(&format!("{ICON_MARK}\nIcon=folio\n")));
    assert_eq!(f_b.claim().unwrap(), ALREADY_PINNED);
    let rel_b = f_b.release().unwrap();
    assert!(rel_b.contains("restored desktop icon"), "{rel_b}");
    assert_eq!(fs::read_to_string(f_b.target()).unwrap(), padded_b);
}

#[test]
fn off_skips_oversized_and_non_utf8_foreign_desktop_files_without_failing() {
    for (label, bytes) in [
        (
            "65537-byte foreign",
            pad_to_exact(STANDALONE_FLEA, DESKTOP_BASE_MAX as usize + 1).into_bytes(),
        ),
        (
            "70000-byte foreign",
            pad_to_exact(STANDALONE_FLEA, 70_000).into_bytes(),
        ),
        (
            "non-utf8 foreign",
            b"[Desktop Entry]\nName=\xff\xfeFlea\nIcon=custom\n".to_vec(),
        ),
    ] {
        let f = IconFixture::new("folio\n");
        let target = f.target();
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, &bytes).unwrap();
        // No omarchy-dock, no state dir, no record: off succeeds cleanly and leaves file untouched.
        let absent = f.root.join("missing-dock");
        let rel = release_with_site_before(
            &absent,
            &f.state_dir(),
            Some(&f.site),
            Instant::now() + DOCK_DEFAULT_BUDGET,
        )
        .unwrap();
        assert_eq!(rel, NO_RECORD, "{label}");
        assert_eq!(fs::read(&target).unwrap(), bytes, "{label}");
    }
}

#[test]
fn route_b_already_pinned_with_valid_record_applies_folder_icon_on_rerun() {
    let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f.seed_standalone(STANDALONE_FLEA);
    f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));

    assert_eq!(f.claim().unwrap(), "dock: already pinned (icon: folio)");
    let written = fs::read_to_string(f.target()).unwrap();
    assert!(written.contains(&format!("{ICON_MARK}\nIcon=folio\n")));
    assert!(written.contains("X-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo\n"));
    assert_eq!(f.claim().unwrap(), ALREADY_PINNED);

    let rel = f.release().unwrap();
    assert_eq!(
        rel,
        "dock: restored folio in place of com.thisisgm.flea; restored desktop icon"
    );
    assert_eq!(fs::read_to_string(f.target()).unwrap(), STANDALONE_FLEA);
}

#[test]
fn data_dir_flock_serializes_claim_and_release_with_installer_and_same_inode() {
    // 1. Release waits on data-home/flea flock, then restores upgraded bytes cleanly.
    let f_rel = IconFixture::new("folio\nchrome\n");
    f_rel.seed_standalone(STANDALONE_FLEA);
    f_rel.claim().unwrap();
    drain_dir_lock(&f_rel.state_dir());
    let data_lock = lock_dir_exclusive(&f_rel.site.data_dir());
    let prog = f_rel.program.clone();
    let state = f_rel.state_dir();
    let site = f_rel.site.clone();
    let handle = thread::spawn(move || {
        release_with_site_before(
            &prog,
            &state,
            Some(&site),
            Instant::now() + DOCK_DEFAULT_BUDGET,
        )
    });
    wait_for_dir_locked(&f_rel.state_dir());
    // While installer holds data_dir lock, release has not touched desktop yet.
    let upgraded_base = STANDALONE_FLEA.replace("Name=Flea\n", "Name=Flea 0.4.5\n");
    let upgraded_marked = apply_route_b(&upgraded_base, "folio").unwrap();
    fs::write(f_rel.target(), &upgraded_marked).unwrap();
    let digest = format!("{:x}", Sha256::digest(upgraded_base.as_bytes()));
    f_rel.write_rel(
        "data-home/flea/desktop-files.json",
        &format!("{{\"applications/com.thisisgm.flea.desktop\":\"{digest}\"}}\n"),
    );
    drop(data_lock);
    let rel_out = handle.join().unwrap().unwrap();
    assert!(rel_out.contains("restored desktop icon"), "{rel_out}");
    assert_eq!(fs::read_to_string(f_rel.target()).unwrap(), upgraded_base);

    // 2. Claim waits on data-home/flea flock, then applies override on top of upgraded bytes.
    let f_clm = IconFixture::new("folio\nchrome\n");
    f_clm.seed_standalone(STANDALONE_FLEA);
    fs::create_dir_all(f_clm.state_dir()).unwrap();
    let data_lock = lock_dir_exclusive(&f_clm.site.data_dir());
    let prog = f_clm.program.clone();
    let state = f_clm.state_dir();
    let site = f_clm.site.clone();
    let handle = thread::spawn(move || {
        claim_with_site_before(
            &prog,
            move || Ok(state),
            move || Ok(Some(site)),
            Instant::now() + DOCK_DEFAULT_BUDGET,
        )
    });
    wait_for_dir_locked(&f_clm.state_dir());
    f_clm.seed_standalone(&upgraded_base);
    drop(data_lock);
    let clm_out = handle.join().unwrap().unwrap();
    assert!(clm_out.contains("(icon: folio)"), "{clm_out}");
    assert_eq!(fs::read_to_string(f_clm.target()).unwrap(), upgraded_marked);

    // 3. No-record release also serializes on data-home/flea flock (and preserves record on lock timeout).
    let f_norec = IconFixture::new("folio\nchrome\n");
    f_norec.seed_standalone(STANDALONE_FLEA);
    f_norec.claim().unwrap();
    drain_dir_lock(&f_norec.state_dir());
    let data_lock = lock_dir_exclusive(&f_norec.site.data_dir());
    let err = release_with_site_before(
        &f_norec.program,
        &f_norec.state_dir(),
        Some(&f_norec.site),
        Instant::now() + Duration::from_millis(400),
    )
    .unwrap_err();
    assert!(err.contains("could not be locked"), "{err}");
    // Dock record must remain intact when icon release fails so retry can complete cleanly.
    assert!(f_norec.state_dir().join(RECORD).is_file());
    fs::remove_file(f_norec.state_dir().join(RECORD)).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let b_worker = Arc::clone(&barrier);
    let prog = f_norec.program.clone();
    let state = f_norec.state_dir();
    let site = f_norec.site.clone();
    let handle = thread::spawn(move || {
        b_worker.wait();
        release_with_site_before(
            &prog,
            &state,
            Some(&site),
            Instant::now() + Duration::from_millis(250),
        )
    });
    barrier.wait();
    let norec_err = handle.join().unwrap().unwrap_err();
    assert!(norec_err.contains("could not be locked"), "{norec_err}");
    drop(data_lock);
    assert_eq!(f_norec.release().unwrap(), "dock: restored desktop icon");
    assert_eq!(
        fs::read_to_string(f_norec.target()).unwrap(),
        STANDALONE_FLEA
    );

    // 4. Same inode for state_dir and data_dir does not self-deadlock.
    let f_same = IconFixture::new("folio\nchrome\n");
    f_same.seed_standalone(STANDALONE_FLEA);
    let shared_dir = f_same.site.data_dir();
    let site = f_same.site.clone();
    let shared_for_claim = shared_dir.clone();
    let out = claim_with_site_before(
        &f_same.program,
        move || Ok(shared_for_claim),
        move || Ok(Some(site)),
        Instant::now() + DOCK_DEFAULT_BUDGET,
    )
    .unwrap();
    assert!(out.contains("(icon: folio)"), "{out}");
    let rel = release_with_site_before(
        &f_same.program,
        &shared_dir,
        Some(&f_same.site),
        Instant::now() + DOCK_DEFAULT_BUDGET,
    )
    .unwrap();
    assert!(rel.contains("restored desktop icon"), "{rel}");
}

#[test]
fn held_data_lock_refuses_claim_without_touching_desktop_then_retry_succeeds() {
    let f = IconFixture::new("folio\nchrome\n");
    f.seed_standalone(STANDALONE_FLEA);
    let data_lock = lock_dir_exclusive(&f.site.data_dir());
    let state = f.state_dir();
    let site = f.site.clone();
    let err = claim_with_site_before(
        &f.program,
        move || Ok(state),
        move || Ok(Some(site)),
        Instant::now() + Duration::from_millis(400),
    )
    .unwrap_err();
    assert!(err.contains("could not be locked"), "{err}");
    assert_eq!(fs::read_to_string(f.target()).unwrap(), STANDALONE_FLEA);
    drop(data_lock);

    let retry = f.claim().unwrap();
    assert_eq!(retry, "dock: already pinned (icon: folio)");
    assert_eq!(
        fs::read_to_string(f.target()).unwrap(),
        apply_route_b(STANDALONE_FLEA, "folio").unwrap()
    );
    let rel = f.release().unwrap();
    assert!(rel.contains("restored desktop icon"), "{rel}");
    assert_eq!(fs::read_to_string(f.target()).unwrap(), STANDALONE_FLEA);
}

#[test]
fn symlinked_replaced_desktop_follows_regular_and_handles_special_targets() {
    let f = IconFixture::new("folio\n");
    let store = f.write_rel(
        "nix-store/folio/share/applications/folio.desktop",
        "[Desktop Entry]\nType=Application\nIcon=folder-custom\n",
    );
    f.root.dir("sys-data/applications");
    symlink(&store, f.root.join("sys-data/applications/folio.desktop")).unwrap();
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folder-custom");

    // Dangling user symlink is treated as missing and falls through to system entry.
    let user_folio = f.root.join("data-home/applications/folio.desktop");
    f.root.dir("data-home/applications");
    symlink(f.root.join("does-not-exist"), &user_folio).unwrap();
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folder-custom");

    // Symlink to FIFO must not block and falls back to dock ID without falling through.
    fs::remove_file(&user_folio).unwrap();
    let fifo = f.root.join("folio.fifo");
    mkfifo(&fifo);
    symlink(&fifo, &user_folio).unwrap();
    let site = f.site.clone();
    let got = within("resolve fifo", move || {
        resolve_replaced_icon(&site, "folio")
    });
    assert_eq!(got, "folio");

    // Symlink to directory and symlink loop both fall back cleanly without falling through.
    fs::remove_file(&user_folio).unwrap();
    symlink(f.root.dir("folio-dir"), &user_folio).unwrap();
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folio");

    fs::remove_file(&user_folio).unwrap();
    let loop_b = f.root.join("data-home/applications/loop-b.desktop");
    symlink(&loop_b, &user_folio).unwrap();
    symlink(&user_folio, &loop_b).unwrap();
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folio");
}
