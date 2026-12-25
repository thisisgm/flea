use super::freshness::{is_fresh, pin_fresh_binary_with_hook};
use super::*;
use std::time::{Duration, SystemTime};

const BIN_LIB_FP: u64 = 3_283_895_225_575_351_656;
const TEST_LIB_FP: u64 = 12_656_767_159_279_271_151;
const RUN_FP: u64 = 1_577_720_228_723_106_350;
const SCRIPT_FP: u64 = 15_326_965_879_161_166_142;
const INPUTS: [&str; 7] = [
    "src/main.rs",
    "src/lib.rs",
    "src/a b.rs",
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "src/startup-order.txt",
];

fn write_at(path: &Path, at: SystemTime, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

struct Sandbox {
    root: PathBuf,
    workspace: PathBuf,
    profile: PathBuf,
    built: PathBuf,
    test_library: PathBuf,
    bin_fp_dir: PathBuf,
    bin_lib_fp_dir: PathBuf,
    run_fp_dir: PathBuf,
    script_fp_dir: PathBuf,
    bin_lib_depfile: PathBuf,
    bin_depfile: PathBuf,
    old: SystemTime,
}

impl Sandbox {
    fn new(tag: &str, legacy: bool) -> Self {
        let root = std::env::temp_dir().join(format!("flea-ca-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (workspace, profile) = (root.join("workspace"), root.join("target/debug"));
        std::fs::create_dir_all(workspace.join("src")).unwrap();
        std::fs::create_dir_all(&profile).unwrap();

        let old = SystemTime::now() - Duration::from_secs(60);
        for rel in INPUTS {
            write_at(&workspace.join(rel), old, "input");
        }
        let unit = |hash: &str| {
            if legacy {
                profile.join(format!(".fingerprint/flea-{hash}"))
            } else {
                profile.join(format!("build/flea/{hash}/fingerprint"))
            }
        };
        let out = |hash: &str, file: &str| {
            if legacy {
                profile.join("deps").join(file)
            } else {
                profile.join(format!("build/flea/{hash}/out")).join(file)
            }
        };

        let unit_bin = out("aaaa", if legacy { "flea-aaaa" } else { "flea" });
        let bin_library = out("bbbb", "libflea-bbbb.rlib");
        let test_library = out("eeee", "libflea-eeee.rlib");
        let (bin_fp_dir, bin_lib_fp_dir, test_lib_fp_dir, run_fp_dir, script_fp_dir) = (
            unit("aaaa"),
            unit("bbbb"),
            unit("eeee"),
            unit("cccc"),
            unit("dddd"),
        );

        write_at(&unit_bin, old + Duration::from_secs(10), "bin");
        let built = profile.join("flea");
        std::fs::hard_link(&unit_bin, &built).unwrap();
        write_at(&bin_library, old + Duration::from_secs(5), "rlib");
        // GUI tests can build their own libflea later than cargo build --bin flea without invalidating flea.
        write_at(&test_library, old + Duration::from_secs(20), "rlib");

        let ws = workspace.canonicalize().unwrap();
        let ver = env!("CARGO_PKG_VERSION");
        let bin_depfile = unit_bin.with_extension("d");
        let bin_lib_depfile = bin_library.with_file_name("flea-bbbb.d");
        std::fs::write(
            &bin_depfile,
            format!(
                "{}: src/main.rs src/a\\ b.rs\n\n# env-dep:CARGO_PKG_VERSION={ver}\n",
                bin_depfile.display()
            ),
        )
        .unwrap();
        std::fs::write(
            &bin_lib_depfile,
            format!(
                "{}: src/lib.rs\n\n# env-dep:CARGO_MANIFEST_DIR={}\n# env-dep:CARGO_PKG_VERSION={ver}\n# env-dep:FLEA_RELEASE_VERSION\n",
                bin_lib_depfile.display(),
                ws.display()
            ),
        )
        .unwrap();

        let write_fp = |dir: &Path, name: &str, body: &str| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(name), body).unwrap();
        };
        let lib_json = format!(
            "{{\"rustc\":1,\"features\":\"[]\",\"target\":7,\"profile\":2,\"path\":99,\"rustflags\":[],\"deps\":[[1,\"build_script_build\",false,{RUN_FP}]]}}"
        );
        write_fp(
            &bin_lib_fp_dir,
            "lib-flea",
            &format!("{:016x}", BIN_LIB_FP.swap_bytes()),
        );
        write_fp(&bin_lib_fp_dir, "lib-flea.json", &lib_json);
        write_at(
            &bin_lib_fp_dir.join("dep-lib-flea"),
            old + Duration::from_secs(3),
            "dep",
        );
        write_fp(
            &test_lib_fp_dir,
            "lib-flea",
            &format!("{:016x}", TEST_LIB_FP.swap_bytes()),
        );
        write_fp(&test_lib_fp_dir, "lib-flea.json", &lib_json);
        write_fp(
            &bin_fp_dir,
            "bin-flea.json",
            &format!(
                "{{\"rustc\":1,\"features\":\"[]\",\"target\":8,\"profile\":2,\"path\":98,\"rustflags\":[],\"deps\":[[1,\"flea\",false,{BIN_LIB_FP}],[1,\"build_script_build\",false,{RUN_FP}]]}}"
            ),
        );
        write_at(
            &bin_fp_dir.join("dep-bin-flea"),
            old + Duration::from_secs(6),
            "dep",
        );
        write_at(
            &run_fp_dir.join("run-build-script-build-script-build"),
            old + Duration::from_secs(2),
            &format!("{:016x}", RUN_FP.swap_bytes()),
        );
        let run_local = if legacy {
            "{\"RerunIfChanged\":{\"paths\":[\"src/startup-order.txt\"]}}".to_owned()
        } else {
            let stdout = run_fp_dir.parent().unwrap().join("run/stdout");
            write_at(&stdout, old + Duration::from_secs(2), "");
            "{\"RerunIfChanged\":{\"output\":\"debug/build/flea/cccc/run/stdout\",\"paths\":[\"src/startup-order.txt\"]}}".to_owned()
        };
        write_fp(
            &run_fp_dir,
            "run-build-script-build-script-build.json",
            &format!(
                "{{\"deps\":[[1,\"build_script_build\",false,{SCRIPT_FP}]],\"local\":[{run_local}]}}"
            ),
        );
        write_fp(
            &script_fp_dir,
            "build-script-build-script-build",
            &format!("{:016x}", SCRIPT_FP.swap_bytes()),
        );
        write_at(
            &script_fp_dir.join("dep-build-script-build-script-build"),
            old + Duration::from_secs(1),
            "dep",
        );
        if !legacy {
            let script_d = script_fp_dir
                .parent()
                .unwrap()
                .join("out/build_script_build.d");
            write_at(
                &script_d,
                old,
                &format!("{}: build.rs\n", script_d.display()),
            );
        }

        Self {
            root,
            workspace,
            profile,
            built,
            test_library,
            bin_fp_dir,
            bin_lib_fp_dir,
            run_fp_dir,
            script_fp_dir,
            bin_lib_depfile,
            bin_depfile,
            old,
        }
    }

    fn touch(&self, rel: &str, at: SystemTime) {
        std::fs::File::options()
            .write(true)
            .open(self.workspace.join(rel))
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    fn fresh(&self) -> Option<PathBuf> {
        let dest = self.root.join("pinned-flea");
        let res = pin_fresh_binary_with_hook(
            &self.workspace,
            &self.built,
            "flea",
            &self.test_library,
            &dest,
            |_| None,
            || {},
        );
        if res.is_none() {
            assert!(!dest.exists(), "rejected pin must not remain on disk");
        }
        res
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn final_artifacts_share_the_profile_on_both_cargo_layouts() {
    for profile in ["debug", "release", "custom-profile"] {
        let root = PathBuf::from("/custom-target/x86_64-unknown-linux-gnu").join(profile);
        for rel in [
            "deps/flea_gui-1234",
            "build/flea-gui/1234/out/flea_gui-1234",
            "examples/ipc-fixture",
        ] {
            assert_eq!(profile_dir(&root.join(rel)), root);
        }
    }
}

#[test]
fn a_missing_final_artifact_still_resolves_to_the_profile() {
    let root = Path::new("/not-built/release");
    assert_eq!(
        profile_dir(&root.join("build/flea/abcd/out/test")).join("flea"),
        root.join("flea")
    );
}

#[test]
fn backend_path_keeps_the_final_binary_name() {
    assert_eq!(binary("flea").file_name().unwrap(), "flea");
}

#[test]
fn fresh_binary_accepts_both_layouts_and_rejects_build_rs_and_startup_order_edits() {
    for (tag, legacy) in [("modern", false), ("legacy", true)] {
        let env = Sandbox::new(tag, legacy);
        assert_eq!(env.fresh(), Some(env.root.join("pinned-flea")));
        for input in [
            "src/main.rs",
            "src/a b.rs",
            "Cargo.toml",
            "Cargo.lock",
            "build.rs",
            "src/startup-order.txt",
        ] {
            env.touch(input, SystemTime::now());
            assert_eq!(env.fresh(), None, "{tag}: {input} is newer");
            env.touch(input, env.old);
        }
        assert_eq!(env.fresh(), Some(env.root.join("pinned-flea")));
    }
}

#[test]
fn empty_depfile_source_list_is_rejected() {
    let env = Sandbox::new("empty-dep", false);
    let ver = env!("CARGO_PKG_VERSION");
    assert!(!is_fresh(
        &env.workspace,
        &env.built,
        &format!("/t/flea.d: \n\n# env-dep:CARGO_PKG_VERSION={ver}\n")
    ));
    assert!(!is_fresh(&env.workspace, &env.built, "/t/flea.d:   \n"));
    assert!(!is_fresh(&env.workspace, &env.built, ""));
}

#[test]
fn feature_flag_mismatch_such_as_flash_test_seam_is_rejected() {
    let env = Sandbox::new("features", false);
    assert!(env.fresh().is_some());
    for json_path in [
        env.bin_fp_dir.join("bin-flea.json"),
        env.bin_lib_fp_dir.join("lib-flea.json"),
    ] {
        let orig = std::fs::read_to_string(&json_path).unwrap();
        std::fs::write(
            &json_path,
            orig.replace(
                "\"features\":\"[]\"",
                "\"features\":\"[\\\"flash-test-seam\\\"]\"",
            ),
        )
        .unwrap();
        assert_eq!(env.fresh(), None, "{}", json_path.display());
        std::fs::write(&json_path, orig).unwrap();
        assert!(env.fresh().is_some());
    }
}

#[test]
fn foreign_workspace_and_mismatched_library_under_shared_target_dir_are_rejected() {
    let env = Sandbox::new("foreign-ws", false);
    let other_ws = env.root.join("other-worktree");
    for rel in INPUTS {
        write_at(&other_ws.join(rel), env.old, "other");
    }
    assert_eq!(
        pin_fresh_binary_with_hook(
            &other_ws,
            &env.built,
            "flea",
            &env.test_library,
            &env.root.join("pinned-other"),
            |_| None,
            || {},
        ),
        None
    );

    let bin_lib_json = env.bin_lib_fp_dir.join("lib-flea.json");
    let orig_lib = std::fs::read_to_string(&bin_lib_json).unwrap();
    std::fs::write(
        &bin_lib_json,
        orig_lib.replace("\"path\":99", "\"path\":100"),
    )
    .unwrap();
    assert_eq!(env.fresh(), None);
    std::fs::write(&bin_lib_json, orig_lib).unwrap();

    let bin_json = env.bin_fp_dir.join("bin-flea.json");
    let orig = std::fs::read_to_string(&bin_json).unwrap();
    std::fs::write(&bin_json, orig.replace(&BIN_LIB_FP.to_string(), "42")).unwrap();
    assert_eq!(env.fresh(), None);
    std::fs::write(&bin_json, orig).unwrap();

    write_at(
        &env.workspace.join("src/extra-build-input.txt"),
        SystemTime::now(),
        "extra",
    );
    std::fs::write(
        env.run_fp_dir.join("run-build-script-build-script-build.json"),
        format!(
            "{{\"deps\":[[1,\"build_script_build\",false,{SCRIPT_FP}]],\"local\":[{{\"RerunIfChanged\":{{\"paths\":[\"src/startup-order.txt\",\"src/extra-build-input.txt\"]}}}}]}}"
        ),
    )
    .unwrap();
    assert_eq!(env.fresh(), None);
}

#[test]
fn pin_binary_survives_unlinking_the_source_artifact() {
    let env = Sandbox::new("pin-link", false);
    let dest = env.profile.join("pinned-flea");
    let pinned = pin_binary(&env.built, &dest).expect("pin succeeds");
    assert_eq!(pinned, dest);
    std::fs::remove_file(&env.built).unwrap();
    assert_eq!(std::fs::read_to_string(&pinned).unwrap(), "bin");
}

#[path = "cargo_artifacts_depinfo_tests.rs"]
mod depinfo_tests;

#[path = "cargo_artifacts_pin_tests.rs"]
mod pin_tests;
