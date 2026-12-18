use super::{backend_extern_args, core_library, locked_dependencies};
use std::{
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    time::UNIX_EPOCH,
};

const LOCK: &str = r#"
[[package]]
name = "flea"
version = "0.4.0"
dependencies = [
 "foldhash 0.2.0",
 "regex",
 "regex-syntax 0.8.11",
 "unicode-normalization",
]

[[package]]
name = "foldhash"
version = "0.1.5"

[[package]]
name = "regex"
version = "1.13.1"
dependencies = [
 "regex-automata",
]

[[package]]
name = "regex-syntax"
version = "0.8.10"

[[package]]
name = "regex-automata"
version = "0.4.14"

[[package]]
name = "unicode-normalization"
version = "0.1.25"
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let parent = std::env::temp_dir().canonicalize().unwrap();
        let created = Command::new("mktemp")
            .arg("-d")
            .arg(parent.join("flea-backend-dependencies.XXXXXXXX"))
            .output()
            .unwrap();
        assert!(created.status.success());
        let path = created.stdout.strip_suffix(b"\n").unwrap();
        let root = PathBuf::from(OsStr::from_bytes(path));
        assert_eq!(root.parent(), Some(parent.as_path()));
        std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        assert!(self.0.is_absolute() && self.0.join(".flea-test-sandbox").is_file());
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn backend_externs_cover_direct_dependencies_with_locked_versions_and_crate_names() {
    let root = Scratch::new();
    std::fs::write(root.0.join("Cargo.lock"), LOCK).unwrap();
    let dependencies = root.0.join("deps");
    std::fs::create_dir(&dependencies).unwrap();
    let packages = [
        ("foldhash", "0.2.0"),
        ("regex", "1.13.1"),
        ("regex-syntax", "0.8.11"),
        ("unicode-normalization", "0.1.25"),
    ];
    assert_eq!(locked_dependencies(LOCK), packages);
    let mut expected = Vec::new();
    for (package, version) in packages {
        let name = package.replace('-', "_");
        let library = dependencies.join(format!("lib{name}-built.rlib"));
        std::fs::write(&library, "").unwrap();
        // A newer Cargo 1.100 unit in the same target dir was built by another rustc.
        let modern = root.0.join(format!("build/{package}/9999/out"));
        std::fs::create_dir_all(&modern).unwrap();
        std::fs::write(modern.join(format!("lib{name}-9999.rlib")), "").unwrap();
        std::fs::write(
            modern.join(format!("{name}-9999.d")),
            format!("target: /registry/{package}-{version}/src/lib.rs\n"),
        )
        .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&library)
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        std::fs::write(
            dependencies.join(format!("{name}-built.d")),
            format!("target: /registry/{package}-{version}/src/lib.rs\n"),
        )
        .unwrap();
        // A newer check-only artifact and an old version must not replace the built rlib.
        std::fs::write(
            dependencies.join(format!("{name}-check.d")),
            format!("target: /registry/{package}-{version}/src/lib.rs\n"),
        )
        .unwrap();
        std::fs::write(dependencies.join(format!("lib{name}-stale.rlib")), "").unwrap();
        std::fs::write(
            dependencies.join(format!("{name}-stale.d")),
            format!("target: /registry/{package}-0.0.0/src/lib.rs\n"),
        )
        .unwrap();
        expected.extend([
            "--extern".to_string(),
            format!("{name}={}", library.display()),
        ]);
    }
    expected.extend([
        "-L".to_owned(),
        format!("dependency={}", dependencies.display()),
    ]);
    assert_eq!(
        backend_extern_args(&root.0, &dependencies.join("test-1234")),
        expected
    );
}

// A libflea rlib and the lib-flea fingerprint cargo writes beside it, as little-endian bytes in hex.
fn built_flea(target: &Path, hash: &str, fingerprint: u64) {
    std::fs::write(target.join(format!("deps/libflea-{hash}.rlib")), "").unwrap();
    let unit = target.join(format!(".fingerprint/flea-{hash}"));
    std::fs::create_dir(&unit).unwrap();
    std::fs::write(
        unit.join("lib-flea"),
        format!("{:016x}", fingerprint.swap_bytes()),
    )
    .unwrap();
}

// A flea-gui test binary whose own fingerprint names the flea fingerprint it links.
fn linked_test(target: &Path, hash: &str, fingerprint: u64) -> PathBuf {
    let unit = target.join(format!(".fingerprint/flea-gui-{hash}"));
    std::fs::create_dir(&unit).unwrap();
    std::fs::write(
        unit.join("test-lib-flea_gui.json"),
        format!(r#"{{"rustc":1,"deps":[[2,"flea_gui",false,3],[4,"flea",false,{fingerprint}]],"local":[]}}"#),
    )
    .unwrap();
    let test = target.join(format!("deps/flea_gui-{hash}"));
    std::fs::write(&test, "").unwrap();
    test
}

fn shared_target() -> Scratch {
    let root = Scratch::new();
    std::fs::create_dir(root.0.join("deps")).unwrap();
    std::fs::create_dir(root.0.join(".fingerprint")).unwrap();
    root
}

// EY-569: a stale rlib, and another tree's written after this test's rlib and before the test relinks, share the dir.
#[test]
fn fix_harness_gate_2_core_library_is_the_rlib_the_test_fingerprint_names() {
    let target = shared_target();
    built_flea(&target.0, "aaaaaaaaaaaaaaaa", 11);
    built_flea(&target.0, "bbbbbbbbbbbbbbbb", 7_573_756_887_539_753_601);
    built_flea(&target.0, "cccccccccccccccc", 33);
    let test = linked_test(&target.0, "eeeeeeeeeeeeeeee", 7_573_756_887_539_753_601);
    assert_eq!(
        core_library(&test),
        target.0.join("deps/libflea-bbbbbbbbbbbbbbbb.rlib")
    );
}

#[test]
#[should_panic(expected = "carries fingerprint 81a2f900c3631b69")]
fn fix_harness_gate_2_no_rlib_with_the_linked_fingerprint_fails_loudly() {
    let target = shared_target();
    built_flea(&target.0, "aaaaaaaaaaaaaaaa", 11);
    let test = linked_test(&target.0, "eeeeeeeeeeeeeeee", 7_573_756_887_539_753_601);
    core_library(&test);
}

fn modern_flea(target: &Path, hash: &str, fingerprint: u64) -> PathBuf {
    let unit = target.join("build/flea").join(hash);
    std::fs::create_dir_all(unit.join("out")).unwrap();
    std::fs::create_dir(unit.join("fingerprint")).unwrap();
    std::fs::write(
        unit.join("fingerprint/lib-flea"),
        format!("{:016x}", fingerprint.swap_bytes()),
    )
    .unwrap();
    let library = unit.join(format!("out/libflea-{hash}.rlib"));
    std::fs::write(&library, "").unwrap();
    library
}

#[test]
fn modern_core_library_keeps_the_exact_linked_fingerprint() {
    let target = Scratch::new();
    modern_flea(&target.0, "aaaaaaaaaaaaaaaa", 11);
    let wanted = modern_flea(&target.0, "bbbbbbbbbbbbbbbb", 7_573_756_887_539_753_601);
    modern_flea(&target.0, "cccccccccccccccc", 33);
    let unit = target.0.join("build/flea-gui/eeeeeeeeeeeeeeee");
    std::fs::create_dir_all(unit.join("fingerprint")).unwrap();
    std::fs::create_dir(unit.join("out")).unwrap();
    std::fs::write(
        unit.join("fingerprint/test-lib-flea_gui.json"),
        r#"{"deps":[[4,"flea",false,7573756887539753601]]}"#,
    )
    .unwrap();
    assert_eq!(
        core_library(&unit.join("out/flea_gui-eeeeeeeeeeeeeeee")),
        wanted
    );
}

#[test]
fn modern_backend_externs_use_locked_rlibs_and_all_transitive_search_paths() {
    let root = Scratch::new();
    std::fs::write(root.0.join("Cargo.lock"), LOCK).unwrap();
    let mut expected = Vec::new();
    let mut directories = Vec::new();
    for (package, version) in locked_dependencies(LOCK) {
        let name = package.replace('-', "_");
        let out = root.0.join("custom/build").join(package).join("1234/out");
        std::fs::create_dir_all(&out).unwrap();
        let library = out.join(format!("lib{name}-1234.rlib"));
        std::fs::write(&library, "").unwrap();
        std::fs::write(
            out.join(format!("{name}-1234.d")),
            format!("target: /registry/{package}-{version}/src/lib.rs\n"),
        )
        .unwrap();
        std::fs::write(
            out.join(format!("{name}-check.d")),
            format!("target: /registry/{package}-{version}/src/lib.rs\n"),
        )
        .unwrap();
        expected.extend([
            "--extern".to_owned(),
            format!("{name}={}", library.display()),
        ]);
        directories.push(out);
        // Older units sorting before and after the newer one, so only the rlib mtime can pick it.
        for hash in ["0000", "ffff"] {
            let stale = root.0.join(format!("custom/build/{package}/{hash}/out"));
            std::fs::create_dir_all(&stale).unwrap();
            let old = std::fs::File::create(stale.join(format!("lib{name}-{hash}.rlib"))).unwrap();
            old.set_modified(UNIX_EPOCH).unwrap();
            std::fs::write(
                stale.join(format!("{name}-{hash}.d")),
                format!("target: /registry/{package}-{version}/src/lib.rs\n"),
            )
            .unwrap();
            directories.push(stale);
        }
    }
    // A newer Cargo 1.99 deps dir in the same target dir was built by another rustc.
    let legacy = root.0.join("custom/deps");
    std::fs::create_dir_all(&legacy).unwrap();
    for (package, version) in locked_dependencies(LOCK) {
        let name = package.replace('-', "_");
        std::fs::write(legacy.join(format!("lib{name}-legacy.rlib")), "").unwrap();
        std::fs::write(
            legacy.join(format!("{name}-legacy.d")),
            format!("target: /registry/{package}-{version}/src/lib.rs\n"),
        )
        .unwrap();
    }
    let transitive = root.0.join("custom/build/regex-automata/5678/out");
    std::fs::create_dir_all(&transitive).unwrap();
    directories.push(transitive);
    directories.sort();
    expected.extend(directories.iter().flat_map(|directory| {
        [
            "-L".to_owned(),
            format!("dependency={}", directory.display()),
        ]
    }));
    assert_eq!(
        backend_extern_args(
            &root.0,
            &root.0.join("custom/build/flea-gui/abcd/out/test-abcd")
        ),
        expected
    );
}

#[test]
fn backend_externs_follow_flea_dependency_fingerprint_over_newer_unrelated_unit() {
    let root = Scratch::new();
    std::fs::write(
        root.0.join("Cargo.lock"),
        "[[package]]\nname = \"flea\"\nversion = \"0.5.1\"\ndependencies = [\n \"toml_edit 0.25.17\",\n]\n\n[[package]]\nname = \"toml_edit\"\nversion = \"0.25.17\"\n",
    )
    .unwrap();
    let profile = root.0.join("debug");
    let test_fp = profile.join("build/flea-gui/test1/fingerprint");
    let test_out = profile.join("build/flea-gui/test1/out");
    std::fs::create_dir_all(&test_fp).unwrap();
    std::fs::create_dir_all(&test_out).unwrap();
    let flea_fp_val: u64 = 0x1111_2222_3333_4444;
    let toml_fp_val: u64 = 0x5555_6666_7777_8888;
    std::fs::write(
        test_fp.join("test-live_backend.json"),
        format!(r#"{{"deps":[[1,"flea",false,{flea_fp_val}]]}}"#),
    )
    .unwrap();
    let test_bin = test_out.join("live_backend-test1");

    modern_flea(&profile, "flea1", flea_fp_val);
    let flea_fp = profile.join("build/flea/flea1/fingerprint");
    std::fs::write(
        flea_fp.join("lib-flea.json"),
        format!(r#"{{"deps":[[2,"toml_edit",false,{toml_fp_val}]]}}"#),
    )
    .unwrap();

    // Older linked toml_edit (with display feature) vs newer unrelated toml_edit (without display).
    for hash in ["linked", "newer"] {
        let out = profile.join("build/toml_edit").join(hash).join("out");
        std::fs::create_dir_all(&out).unwrap();
        let rlib = std::fs::File::create(out.join(format!("libtoml_edit-{hash}.rlib"))).unwrap();
        if hash == "linked" {
            rlib.set_modified(UNIX_EPOCH).unwrap();
        }
        std::fs::write(
            out.join(format!("toml_edit-{hash}.d")),
            "target: /registry/toml_edit-0.25.17/src/lib.rs\n",
        )
        .unwrap();
    }
    let linked_fp = profile.join("build/toml_edit/linked/fingerprint");
    std::fs::create_dir_all(&linked_fp).unwrap();
    let linked_rlib = profile.join("build/toml_edit/linked/out/libtoml_edit-linked.rlib");
    std::fs::write(
        linked_fp.join("lib-toml_edit"),
        format!("{:016x}", toml_fp_val.swap_bytes()),
    )
    .unwrap();
    let args = backend_extern_args(&root.0, &test_bin);
    assert!(
        args.contains(&format!("toml_edit={}", linked_rlib.display())),
        "expected linked toml_edit, got {args:?}"
    );
}

fn legacy_unicode_width_fixture(target: &Path, with_linked_rlib: bool) -> (PathBuf, PathBuf) {
    let lock = "[[package]]\nname = \"flea\"\nversion = \"0.5.1\"\ndependencies = [\n \"unicode-width 0.2.2\",\n]\n";
    std::fs::write(target.join("Cargo.lock"), lock).unwrap();
    let test = linked_test(target, "test1", 11);
    built_flea(target, "flea1", 11);
    let flea_json = target.join(".fingerprint/flea-flea1/lib-flea.json");
    std::fs::write(flea_json, r#"{"deps":[[2,"unicode_width",false,22]]}"#).unwrap();
    let linked = target.join(".fingerprint/unicode-width-linked");
    std::fs::create_dir(&linked).unwrap();
    let fp = format!("{:016x}", 22_u64.swap_bytes());
    std::fs::write(linked.join("lib-unicode_width"), fp).unwrap();
    let library = target.join("deps/libunicode_width-linked.rlib");
    if with_linked_rlib {
        let old = std::fs::File::create(&library).unwrap();
        old.set_modified(UNIX_EPOCH).unwrap();
    }
    std::fs::write(target.join("deps/libunicode_width-newer.rlib"), "").unwrap();
    for hash in ["linked", "newer"] {
        let info = target.join(format!("deps/unicode_width-{hash}.d"));
        std::fs::write(info, "target: /registry/unicode-width-0.2.2/src/lib.rs\n").unwrap();
    }
    (test, library)
}

#[test]
fn legacy_backend_externs_use_the_linked_hyphenated_package() {
    let target = shared_target();
    let (test, library) = legacy_unicode_width_fixture(&target.0, true);
    let args = backend_extern_args(&target.0, &test);
    let expected = format!("unicode_width={}", library.display());
    assert!(args.contains(&expected), "{args:?}");
}

#[test]
#[should_panic(expected = "no unicode_width rlib")]
fn legacy_backend_externs_fail_when_a_linked_rlib_is_missing() {
    let target = shared_target();
    let (test, _) = legacy_unicode_width_fixture(&target.0, false);
    backend_extern_args(&target.0, &test);
}
