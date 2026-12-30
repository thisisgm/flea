use super::*;

fn preserved(mode: &str) {
    run_in_child(
        &format!("part_tests::a_gio_{mode}_does_not_own_part"),
        mode,
        |root| {
            test_set_min_bytes(Some(1));
            let remote_dir = root.join("gvfs/sftp:host=127.0.0.1,user=gm/work");
            let local = root.join("local");
            fs::create_dir_all(&remote_dir).unwrap();
            fs::create_dir(&local).unwrap();
            let src = remote_dir.join("input");
            fs::write(&src, "source file").unwrap();
            let dst = local.join("result");
            let ready = root.join("ready");
            unsafe { env::set_var("FAKE_GIO_READY", &ready) };
            let cancel = AtomicBool::new(false);
            std::thread::scope(|scope| {
                if mode == "cancel_part" {
                    scope.spawn(|| {
                        for _ in 0..200 {
                            if ready.is_file() {
                                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    });
                }
                let mut p = Progress {
                    cancel: &cancel, on_bytes: &mut |_, _| {}, partial: None, tree: None,
                    manifest: None, durability: None, for_move: false, copied_entries: 0,
                };
                assert!(copy_any(&src, &dst, &mut p).is_err());
                assert!(!dst.exists());
                let output = fs::read_to_string(&ready).unwrap();
                assert_eq!(fs::read_to_string(output).ok().as_deref(), Some("theirs"), "{mode}");
            });
        },
    );
}

#[test]
fn a_gio_occupied_part_does_not_own_part() {
    preserved("occupied_part");
}

#[test]
fn a_gio_error_part_does_not_own_part() {
    preserved("error_part");
}

#[test]
fn a_gio_cancel_part_does_not_own_part() {
    preserved("cancel_part");
}
