use super::*;
use crate::backend::testdir::TestDir;
use crate::update::{channel, Channel};
use std::os::unix::fs::PermissionsExt;

const OLD_PROGRAM: &[u8] = b"#!/bin/sh\nexit 1\n";

fn installed(root: &TestDir) -> Install {
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let base = root.join("flea/versions/0.4.3/bin");
    make_tree(&base, 0o755).unwrap();
    fs::write(base.parent().unwrap().join(META), "sha256=old\n").unwrap();
    let program = base.join("flea");
    flea::executable_file::write(&program, OLD_PROGRAM, 0o755).unwrap();
    symlink("versions/0.4.3", root.join("flea/current")).unwrap();
    Install::detect(&program).unwrap()
}

fn bundle(root: &TestDir, name: &str, reported: &str) -> fs::File {
    bundle_with(root, name, reported, "")
}

fn bundle_with(root: &TestDir, name: &str, reported: &str, before_report: &str) -> fs::File {
    let source = root.dir(&format!("{name}/flea-0.4.4-linux-{ARCH}"));
    let path = source.join("flea");
    flea::executable_file::write(
        &path,
        format!(
            "#!/bin/sh\nset -eu\n[ \"$#\" -eq 1 ] && [ \"$1\" = --version ] || exit 1\n\
             install_root=\"${{0%/*}}/../../..\"\n\
             [ \"$(readlink \"$install_root/current\")\" = versions/0.4.3 ]\n\
             {before_report}\nprintf '%s\\n' '{reported}'\n"
        )
        .as_bytes(),
        0o755,
    )
    .unwrap();
    flea::executable_file::write(&source.join("flea-gui"), b"gui", 0o755).unwrap();
    fs::create_dir(source.join("tools")).unwrap();
    for helper in HELPERS {
        flea::executable_file::write(&source.join("tools").join(helper), b"helper", 0o755).unwrap();
    }
    for dir in ASSET_DIRS {
        make_tree(&source.join(dir), 0o755).unwrap();
    }
    make_tree(&source.join("ui/boot"), 0o755).unwrap();
    for file in ASSET_FILES {
        fs::write(source.join(file), b"asset").unwrap();
    }
    let archive = root.join(&format!("{name}.tar.gz"));
    assert!(Command::new("tar")
        .args(["--format=gnu", "-czf"])
        .arg(&archive)
        .arg("-C")
        .arg(source.parent().unwrap())
        .arg(source.file_name().unwrap())
        .status()
        .unwrap()
        .success());
    fs::File::open(archive).unwrap()
}

#[test]
fn update_standalone_swaps_current_after_smoke_and_retains_the_previous_version() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    installed
        .apply(bundle(&root, "good", "0.4.4"), "0.4.4", "checksum", || {
            Ok(())
        })
        .unwrap();
    assert_eq!(
        fs::read_link(root.join("flea/current")).unwrap(),
        Path::new("versions/0.4.4")
    );
    assert!(root.join("flea/versions/0.4.3/bin/flea").is_file());
    assert!(root.join("flea/current/lib/flea/flea-portal").is_file());
    assert!(Install::detect(&root.join("flea/versions/0.4.4/bin/flea")).is_some());
    assert!(installed
        .apply(bundle(&root, "stale", "0.4.4"), "0.4.4", "checksum", || Ok(
            ()
        ))
        .unwrap_err()
        .to_string()
        .contains("changed on disk"));
}

#[test]
fn update_standalone_retry_reclaims_interrupted_downloads_and_unpacking() {
    fn interrupted(parent: &Path, id: usize, relative: &str) -> std::path::PathBuf {
        let stage = parent.join(format!(".flea-update-99-1700000000000000000-{id}"));
        make_tree(&stage, 0o700).unwrap();
        fs::write(stage.join(".flea-update-work"), b"locked\n").unwrap();
        let partial = stage.join(relative);
        make_tree(partial.parent().unwrap(), 0o700).unwrap();
        fs::write(partial, b"interrupted").unwrap();
        stage
    }

    let root = TestDir::new("update-standalone-retry");
    let installed = installed(&root);
    let install_root = installed.0.root();
    let cache = root.join("flea-updates");
    make_tree(&cache, 0o700).unwrap();
    let asset = format!("flea-v0.4.4-linux-{ARCH}.tar.gz");
    let nightly = format!("flea-v0.4.4-nightly.20261210.42-linux-{ARCH}.tar.gz");
    let unpacked = format!("flea-0.4.4-linux-{ARCH}/flea");
    let nightly_unpacked = format!("flea-0.4.4-nightly.20261210.42-linux-{ARCH}/flea");
    let stages = [(&asset, &unpacked), (&nightly, &nightly_unpacked)];
    let mut abandoned = Vec::new();
    for (id, (partial_asset, partial_bundle)) in stages.into_iter().enumerate() {
        abandoned.extend([
            interrupted(&cache, id, partial_asset),
            interrupted(install_root, id, partial_bundle),
        ]);
    }
    let active_download = WorkDir::new(&cache).unwrap();
    let active_asset = active_download.path().join(&asset);
    fs::write(&active_asset, b"active download").unwrap();
    let active_stage = WorkDir::new(install_root).unwrap();
    let active_file = active_stage.path().join(&unpacked);
    make_tree(active_file.parent().unwrap(), 0o755).unwrap();
    fs::write(&active_file, b"active extraction").unwrap();
    let unrelated = install_root.join("keep");
    fs::write(&unrelated, b"unrelated").unwrap();
    let foreign_file = interrupted(install_root, 2, "foreign").join("foreign");

    let _retry = WorkDir::download(&cache).unwrap();
    installed
        .apply(bundle(&root, "retry", "0.4.4"), "0.4.4", "checksum", || {
            assert_eq!(
                fs::read_link(install_root.join("current")).unwrap(),
                Path::new("versions/0.4.3")
            );
            Ok(())
        })
        .unwrap();

    assert!(abandoned.iter().all(|path| !path.exists()));
    assert_eq!(fs::read(active_asset).unwrap(), b"active download");
    assert_eq!(fs::read(active_file).unwrap(), b"active extraction");
    assert_eq!(fs::read(unrelated).unwrap(), b"unrelated");
    assert_eq!(fs::read(foreign_file).unwrap(), b"interrupted");
    assert_eq!(
        fs::read_link(install_root.join("current")).unwrap(),
        Path::new("versions/0.4.4")
    );
    assert_eq!(
        fs::read(install_root.join("versions/0.4.3/bin/flea")).unwrap(),
        OLD_PROGRAM
    );
    assert!(install_root.join("versions/0.4.4/bin/flea").is_file());
}

#[test]
fn update_standalone_smoke_failure_leaves_current_and_the_previous_version_intact() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    let error = installed
        .apply(
            bundle(&root, "bad", "0.3.0"),
            "0.4.4",
            "checksum",
            || Ok(()),
        )
        .unwrap_err();
    assert!(error.to_string().contains("expected version"));
    assert_eq!(
        installed.0.current().unwrap(),
        root.join("flea/versions/0.4.3")
    );
    assert!(!root.join("flea/versions/0.4.4").exists());
    assert_eq!(
        fs::read(root.join("flea/current/bin/flea")).unwrap(),
        OLD_PROGRAM
    );
}

#[test]
fn update_standalone_refuses_incomplete_reused_versions() {
    type Damage = fn(&Path) -> io::Result<()>;
    let cases: [(&str, &str, Damage); 7] = [
        ("bin/flea-gui", "could not open", |path| {
            fs::remove_file(path)
        }),
        ("bin/flea-gui", "is empty", |path| fs::write(path, [])),
        ("bin/flea-gui", "is not executable", |path| {
            fs::set_permissions(path, fs::Permissions::from_mode(0o644))
        }),
        ("lib/flea/flea-portal", "could not open", |path| {
            fs::remove_file(path)
        }),
        (
            "share/flea/ui/boot/shell.qml",
            "invalid standalone asset",
            |path| fs::remove_file(path),
        ),
        ("lib/flea", "invalid standalone directory", |path| {
            fs::rename(path, path.with_file_name("moved"))
        }),
        ("share/flea/i18n", "invalid standalone directory", |path| {
            fs::remove_dir(path)
        }),
    ];
    for (relative, reason, damage) in cases {
        let root = TestDir::new("update-reuse");
        let installed = installed(&root);
        let bundle = bundle(&root, "good", "0.4.4");
        installed
            .apply(bundle.try_clone().unwrap(), "0.4.4", "checksum", || Ok(()))
            .unwrap();
        let current = root.join("flea/current");
        fs::remove_file(&current).unwrap();
        symlink("versions/0.4.3", &current).unwrap();
        let path = root.join("flea/versions/0.4.4").join(relative);
        damage(&path).unwrap();
        let error = installed
            .apply(bundle, "0.4.4", "checksum", || Ok(()))
            .unwrap_err()
            .to_string();
        assert!(error.contains(reason), "{error}");
        assert!(error.contains(path.to_str().unwrap()), "{error}");
        assert_eq!(fs::read_link(current).unwrap(), Path::new("versions/0.4.3"));
    }
}

#[test]
fn update_standalone_rechecks_the_preference_after_smoke_before_activation() {
    let root = TestDir::new("update-channel-race");
    let installed = installed(&root);
    let store = crate::uistore::Store::at(&root.dir("state"), &root.dir("config"));
    channel::write(&store, Channel::Nightly).unwrap();
    let track = channel::read_from(&store, Channel::Stable).unwrap().channel;
    assert_eq!(track, Channel::Nightly);
    let switch = r#"printf '%s\n' '{"updates":{"channel":"stable","channelSetByUser":true}}' > "$install_root/../state/flea/ui.json""#;
    let bundle = bundle_with(&root, "change", "0.4.4", switch);
    let error = installed
        .apply(bundle, "0.4.4", "checksum", || {
            channel::ensure(track, channel::read_from(&store, Channel::Stable)?)
        })
        .unwrap_err();
    assert_eq!(
        channel::read_from(&store, Channel::Nightly)
            .unwrap()
            .channel,
        Channel::Stable
    );
    assert!(
        error
            .to_string()
            .contains("selected update channel changed"),
        "{error}"
    );
    assert_eq!(
        fs::read_link(root.join("flea/current")).unwrap(),
        Path::new("versions/0.4.3")
    );
    assert!(!root.join("flea/versions/0.4.4").exists());
}

#[test]
fn update_standalone_detect_rejects_a_flat_launcher() {
    let root = TestDir::new("update-flat");
    let installed = installed(&root);
    let flat = installed.0.running().join("flea");
    let launcher = installed.0.running().join("bin/flea");
    fs::copy(&launcher, &flat).unwrap();
    assert!(Install::detect(&launcher).is_some());
    assert!(Install::detect(&flat).is_none());
}

#[test]
fn update_standalone_reaps_a_hung_launcher_after_oversized_output() {
    let root = TestDir::new("update-smoke-output");
    let bin = root.join("bin");
    make_tree(&bin, 0o755).unwrap();
    let pid_file = root.join("pid");
    flea::executable_file::write(
        &bin.join("flea"),
        format!(
            r#"#!/bin/sh
markers="${{0%/*}}/.."
printf '%s\n' "$$" > "$markers/pid"
trap '' PIPE
printf '%s' '{}' || exit 1
printf wrote > "$markers/wrote"
trap 'printf term > "$markers/term"; exit 143' TERM
# Record completion before the parent shell can run a deferred TERM trap.
/bin/sh -c 'sleep 4 && printf done > "$1/finished"' sh "$markers"
"#,
            "x".repeat(SMOKE_OUTPUT_LIMIT as usize + 1)
        )
        .as_bytes(),
        0o755,
    )
    .unwrap();
    let error = smoke_with_timeout(root.path(), "0.4.4", "0.5s").unwrap_err();
    assert!(error.to_string().contains("expected version"), "{error}");
    assert!(
        root.join("wrote").exists(),
        "launcher did not write oversized output"
    );
    assert!(
        root.join("term").exists(),
        "timeout did not terminate launcher"
    );
    let pid: u32 = fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        !Path::new("/proc").join(pid.to_string()).exists(),
        "staged launcher {pid} survived"
    );
    assert!(
        !root.join("finished").exists(),
        "launcher returned from sleep"
    );
}

#[test]
fn update_standalone_never_follows_a_destination_version_symlink() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    symlink("0.4.3", root.join("flea/versions/0.4.4")).unwrap();
    assert!(installed
        .apply(bundle(&root, "good", "0.4.4"), "0.4.4", "checksum", || Ok(
            ()
        ))
        .is_err());
    assert_eq!(
        installed.0.current().unwrap(),
        root.join("flea/versions/0.4.3")
    );
}

#[test]
fn update_standalone_respects_the_installers_directory_lock() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    let lock = fs::File::open(root.join("flea")).unwrap();
    assert!(crate::uistore::try_lock_exclusive(&lock).unwrap());
    let result = installed.apply(bundle(&root, "good", "0.4.4"), "0.4.4", "checksum", || {
        Ok(())
    });
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("another standalone install"));
    assert_eq!(
        installed.0.current().unwrap(),
        root.join("flea/versions/0.4.3")
    );
}

#[test]
fn update_standalone_unlocks_even_with_an_inherited_descriptor() {
    let root = TestDir::new("update-standalone");
    let lock = InstallLock::take(root.path()).unwrap();
    // A fork duplicates this same open file description until the child execs.
    let inherited = lock.0.try_clone().unwrap();
    let probe = fs::File::open(root.path()).unwrap();
    assert!(!crate::uistore::try_lock_exclusive(&probe).unwrap());
    drop(lock);
    assert!(crate::uistore::try_lock_exclusive(&probe).unwrap());
    drop(inherited);
}

#[test]
fn update_standalone_relaunch_uses_current_and_closes_inherited_descriptors() {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    const MIN_INHERITED_FD: i32 = 100;
    let root = TestDir::new("update-relaunch");
    let installed = installed(&root);
    installed
        .apply(
            bundle(&root, "new", "0.4.4"),
            "0.4.4",
            "checksum",
            || Ok(()),
        )
        .unwrap();
    let file = fs::File::open(root.file("open", "")).unwrap();
    // SAFETY: file is open and F_DUPFD takes an integer minimum and leaves CLOEXEC clear.
    let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, MIN_INHERITED_FD) };
    assert!(fd >= MIN_INHERITED_FD);
    // SAFETY: successful F_DUPFD returns a new descriptor owned by this test.
    let inherited = unsafe { OwnedFd::from_raw_fd(fd) };
    root.executable(
        "flea/versions/0.4.4/bin/flea",
        format!("#!/bin/sh\n[ ! -e /proc/self/fd/{fd} ]\n").as_bytes(),
        0o755,
    );
    assert!(installed.relaunch().unwrap().wait().unwrap().success());
    drop(inherited);
}
