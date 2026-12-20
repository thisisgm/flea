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
