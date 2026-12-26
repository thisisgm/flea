use super::*;

#[test]
fn replacing_shared_built_path_after_pin_keeps_verified_binary() {
    let env = Sandbox::new("pin-race-after", false);
    let dest = env.root.join("owned/pinned-flea");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    let built = env.built.clone();
    let pinned = pin_fresh_binary_with_hook(
        &env.workspace,
        &env.built,
        "flea",
        &env.test_library,
        &dest,
        |_| None,
        || {
            std::fs::remove_file(&built).unwrap();
            std::fs::write(&built, "rogue-feature-bin").unwrap();
        },
    )
    .expect("pinning first keeps the verified inode even when the shared path is replaced");
    assert_eq!(pinned, dest);
    assert_eq!(std::fs::read_to_string(&pinned).unwrap(), "bin");
    assert_eq!(
        std::fs::read_to_string(&env.built).unwrap(),
        "rogue-feature-bin"
    );
}

#[test]
fn replacing_shared_built_path_before_pin_rejects_and_removes_pin() {
    let env = Sandbox::new("pin-race-before", false);
    let dest = env.root.join("owned/rejected-flea");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::remove_file(&env.built).unwrap();
    std::fs::write(&env.built, "rogue-feature-bin").unwrap();
    assert_eq!(
        pin_fresh_binary_with_hook(
            &env.workspace,
            &env.built,
            "flea",
            &env.test_library,
            &dest,
            |_| None,
            || {},
        ),
        None
    );
    assert!(!dest.exists(), "a rejected pin must be removed");
}

#[test]
fn copy_pinned_with_meta_preserves_open_fd_identity_and_bytes() {
    let env = Sandbox::new("pin-copy-fd", false);
    let dest = env.root.join("owned/copied-flea");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    let orig_meta = std::fs::metadata(&env.built).unwrap();
    let record = copy_pinned_with_meta(&env.built, &dest).expect("copy pin succeeds");
    assert_eq!((record.dev, record.ino), (orig_meta.dev(), orig_meta.ino()));
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "bin");
}

#[test]
fn pinned_binary_drop_removes_file_and_owned_directory() {
    let env = Sandbox::new("pin-drop-clean", false);
    let dir = env.root.join("owned-pin-dir");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("flea-backend");
    let pinned_path = pin_fresh_binary_with_hook(
        &env.workspace,
        &env.built,
        "flea",
        &env.test_library,
        &path,
        |_| None,
        || {},
    )
    .expect("fresh pin succeeds");
    let guard = PinnedBinary {
        path: pinned_path,
        dir: Some(dir.clone()),
    };
    assert!(guard.path().is_file());
    std::fs::remove_file(&env.built).unwrap();
    assert_eq!(std::fs::read_to_string(guard.path()).unwrap(), "bin");
    drop(guard);
    assert!(!path.exists(), "pinned file must be removed on drop");
    assert!(!dir.exists(), "owned pin directory must be removed on drop");
}
