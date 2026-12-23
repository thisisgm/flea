use super::tests::{installed, make_bundle};
use super::*;
use crate::backend::testdir::TestDir;

fn assert_clean_tree(dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        assert_ne!(entry.file_name(), "__pycache__");
        let kind = entry.file_type().unwrap();
        assert!(!kind.is_symlink(), "{:?}", entry.path());
        if kind.is_dir() {
            assert_clean_tree(&entry.path());
        }
    }
}

#[test]
fn update_standalone_swaps_current_after_smoke_and_retains_the_previous_version() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    let bundle = make_bundle(&root, "good", "0.4.4", "", |source| {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(Command::new("sh")
            .arg(repo.join("packaging/install-bundled-plugins.sh"))
            .arg(repo.join("examples/plugins"))
            .arg(source.join("examples/plugins"))
            .status()
            .unwrap()
            .success());
    });
    installed.apply(bundle, "0.4.4", "checksum", || Ok(())).unwrap();
    let plugins = root.join("flea/versions/0.4.4/share/flea/plugins");
    executable(&plugins.join("file-icons/plugin.py")).unwrap();
    for provider in [
        "box",
        "google-drive",
        "icloud-drive",
        "mega",
        "nextcloud",
        "onedrive",
        "pcloud",
        "proton-drive",
        "s3-b2",
    ] {
        let dir = plugins.join(provider);
        open_regular(&dir.join("manifest.json")).unwrap();
        executable(&dir.join("bin/run")).unwrap();
    }
    open_regular(&plugins.join("file-icons/manifest.json")).unwrap();
    assert_eq!(fs::read_dir(&plugins).unwrap().count(), 10);
    assert_clean_tree(&plugins);
    assert!(!plugins.with_file_name("examples").exists());
    assert_eq!(
        fs::read_link(root.join("flea/current")).unwrap(),
        Path::new("versions/0.4.4")
    );
    assert!(root.join("flea/versions/0.4.3/bin/flea").is_file());
    assert!(root.join("flea/current/lib/flea/flea-portal").is_file());
    executable(&root.join("flea/versions/0.4.4/bin/flea-airdrop")).unwrap();
    executable(&root.join("flea/versions/0.4.4/lib/flea/flea-airdropd")).unwrap();
    assert!(!root.join("flea/versions/0.4.4/share/flea/flea-airdrop").exists());
    assert!(!root.join("flea/versions/0.4.4/share/flea/flea-airdropd").exists());
    assert!(Install::detect(&root.join("flea/versions/0.4.4/bin/flea")).is_some());
    assert!(installed
        .apply(
            make_bundle(&root, "stale", "0.4.4", "", |_| {}),
            "0.4.4",
            "checksum",
            || Ok(()),
        )
        .unwrap_err()
        .to_string()
        .contains("changed on disk"));
}

#[test]
fn update_standalone_refuses_missing_or_non_executable_airdrop_binaries() {
    use std::os::unix::fs::PermissionsExt;
    type Damage = fn(&Path) -> io::Result<()>;
    let cases: [(&str, &str, Damage); 4] = [
        ("bin/flea-airdrop", "could not open", |path| {
            fs::remove_file(path)
        }),
        ("bin/flea-airdrop", "is not executable", |path| {
            fs::set_permissions(path, fs::Permissions::from_mode(0o644))
        }),
        ("lib/flea/flea-airdropd", "could not open", |path| {
            fs::remove_file(path)
        }),
        ("lib/flea/flea-airdropd", "is not executable", |path| {
            fs::set_permissions(path, fs::Permissions::from_mode(0o644))
        }),
    ];
    for (relative, reason, damage) in cases {
        let root = TestDir::new("update-airdrop-validate");
        let installed = installed(&root);
        let bundle = make_bundle(&root, "good", "0.4.4", "", |_| {});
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
    }
}
