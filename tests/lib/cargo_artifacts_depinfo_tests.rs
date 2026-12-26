use super::*;

#[test]
fn edits_saved_during_cargo_build_before_link_finish_are_rejected() {
    for (tag, legacy) in [("depinfo-race-1100", false), ("depinfo-race-199", true)] {
        let env = Sandbox::new(tag, legacy);
        assert_eq!(env.fresh(), Some(env.root.join("pinned-flea")));

        // Binary source saved after dep-bin-flea (old+6s) but before built (old+10s).
        env.touch("src/main.rs", env.old + Duration::from_secs(8));
        assert_eq!(env.fresh(), None, "{tag}: bin race");
        env.touch("src/main.rs", env.old);
        assert!(env.fresh().is_some(), "{tag}: bin restored");

        // Library source saved after dep-lib-flea (old+3s) but before dep-bin-flea and built.
        env.touch("src/lib.rs", env.old + Duration::from_secs(4));
        assert_eq!(env.fresh(), None, "{tag}: lib race");
        env.touch("src/lib.rs", env.old);
        assert!(env.fresh().is_some(), "{tag}: lib restored");

        // Required manifest inputs saved after dep-lib-flea (old+3s) but before built.
        for rel in ["Cargo.toml", "Cargo.lock"] {
            env.touch(rel, env.old + Duration::from_secs(4));
            assert_eq!(env.fresh(), None, "{tag}: {rel} race");
            env.touch(rel, env.old);
            assert!(env.fresh().is_some(), "{tag}: {rel} restored");
        }

        // Build script input saved after run/stdout (old+2s) but before dep-lib-flea and built.
        env.touch(
            "src/startup-order.txt",
            env.old + Duration::from_millis(2500),
        );
        assert_eq!(env.fresh(), None, "{tag}: startup-order race");
        env.touch("src/startup-order.txt", env.old);
        assert!(env.fresh().is_some(), "{tag}: startup-order restored");

        // Incremental binary rebuild: binary source newer than dep-lib-flea (old+3s)
        // but older than dep-bin-flea (old+6s) stays fresh.
        env.touch("src/main.rs", env.old + Duration::from_secs(5));
        assert!(env.fresh().is_some(), "{tag}: incremental bin rebuild");
        env.touch("src/main.rs", env.old);
    }

    // Build script source saved after dep-build-script (old+1s) but before run/stdout and built.
    let env = Sandbox::new("depinfo-build-rs-race", false);
    env.touch("build.rs", env.old + Duration::from_millis(1500));
    assert_eq!(env.fresh(), None);
    env.touch("build.rs", env.old);
    assert!(env.fresh().is_some());
}

#[test]
fn missing_dep_info_files_fail_closed() {
    let env = Sandbox::new("depinfo-missing", false);
    assert!(env.fresh().is_some());

    for (path, at) in [
        (
            env.bin_fp_dir.join("dep-bin-flea"),
            env.old + Duration::from_secs(6),
        ),
        (
            env.bin_lib_fp_dir.join("dep-lib-flea"),
            env.old + Duration::from_secs(3),
        ),
        (
            env.script_fp_dir
                .join("dep-build-script-build-script-build"),
            env.old + Duration::from_secs(1),
        ),
    ] {
        std::fs::remove_file(&path).unwrap();
        assert_eq!(env.fresh(), None, "missing {}", path.display());
        write_at(&path, at, "dep");
        assert!(env.fresh().is_some(), "restored {}", path.display());
    }
}

#[test]
fn env_dep_mismatches_are_rejected() {
    let env = Sandbox::new("env-dep", false);
    assert!(env.fresh().is_some());
    assert_eq!(
        pin_fresh_binary_with_hook(
            &env.workspace,
            &env.built,
            "flea",
            &env.test_library,
            &env.root.join("pinned-env"),
            |k| (k == "FLEA_RELEASE_VERSION").then(|| "9.9.9".to_owned()),
            || {},
        ),
        None
    );

    let orig_lib_d = std::fs::read_to_string(&env.bin_lib_depfile).unwrap();
    std::fs::write(
        &env.bin_lib_depfile,
        orig_lib_d.replace(
            "# env-dep:FLEA_RELEASE_VERSION",
            "# env-dep:FLEA_RELEASE_VERSION=9.9.9",
        ),
    )
    .unwrap();
    assert_eq!(env.fresh(), None);
    std::fs::write(&env.bin_lib_depfile, &orig_lib_d).unwrap();

    let orig_bin_d = std::fs::read_to_string(&env.bin_depfile).unwrap();
    std::fs::write(
        &env.bin_depfile,
        orig_bin_d.replace(env!("CARGO_PKG_VERSION"), "0.0.0-stale"),
    )
    .unwrap();
    assert_eq!(env.fresh(), None);
}
