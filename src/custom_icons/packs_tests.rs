use super::*;
use crate::backend::testdir::TestDir;

fn pack(root: &TestDir, manifest: &str) -> PathBuf {
    let path = root.join("icons/work");
    fs::create_dir_all(&path).unwrap();
    for icon in [
        "default.svg",
        "project.svg",
        "rust.svg",
        "video.webp",
        "exact.png",
    ] {
        fs::write(path.join(icon), []).unwrap();
    }
    fs::write(path.join(PACK), manifest).unwrap();
    path
}

#[test]
fn pack_resolves_case_extensions_exact_aliases_and_wildcards() {
    let root = TestDir::new("icon-pack");
    let aliases = Aliases::from_sources(["video/x-matroska video/matroska"]);
    let path = pack(
        &root,
        r#"name = "Work"
author = "GM"
theme = "Papirus-Dark"
[folders]
default = "default.svg"
Projects = "project.svg"
[extensions]
rs = "rust.svg"
[mime]
"video/*" = "video.webp"
"video/x-matroska" = "exact.png"
"#,
    );
    let mut packs = discover(root.path(), &aliases);
    let pack = packs.pop().unwrap();
    assert_eq!(pack.theme.as_deref(), Some("Papirus-Dark"));
    assert_eq!(pack.folder("PROJECTS"), path.join("project.svg").to_str());
    assert_eq!(pack.folder("Other"), path.join("default.svg").to_str());
    assert_eq!(pack.extension("src.RS"), path.join("rust.svg").to_str());
    assert_eq!(
        pack.mime("video/matroska", &aliases),
        path.join("exact.png").to_str()
    );
    assert_eq!(
        pack.mime("video/webm", &aliases),
        path.join("video.webp").to_str()
    );
    assert_eq!(pack.mime("text/plain", &aliases), None);
}

#[test]
fn traversal_and_symlink_entries_are_skipped_and_oversized_manifests_are_rejected() {
    let root = TestDir::new("icon-pack-escape");
    let aliases = Aliases::from_sources([]);
    let path = pack(&root, "name='Work'\n[folders]\ndefault='../escape.svg'");
    let escape = root.file("escape.svg", "");
    assert_eq!(discover(root.path(), &aliases)[0].folder("Other"), None);
    std::os::unix::fs::symlink(escape, path.join("escape.svg")).unwrap();
    fs::write(
        path.join(PACK),
        "name='Work'\n[folders]\ndefault='escape.svg'",
    )
    .unwrap();
    assert_eq!(discover(root.path(), &aliases)[0].folder("Other"), None);
    fs::write(path.join(PACK), vec![b' '; (LIMIT + 1) as usize]).unwrap();
    assert!(discover(root.path(), &aliases).is_empty());
}

#[test]
fn opening_the_icons_folder_creates_a_readable_starter_only_once() {
    let root = TestDir::new("icon-pack-starter");
    let path = open_packs(root.path()).unwrap();
    assert!(path.join("README.txt").is_file());
    assert_eq!(
        discover(root.path(), &Aliases::from_sources([]))[0].id,
        "example-pack"
    );
    let manifest = path.join("example-pack/pack.toml");
    fs::write(&manifest, "name='My pack'").unwrap();
    assert_eq!(open_packs(root.path()).unwrap(), path);
    assert_eq!(fs::read_to_string(&manifest).unwrap(), "name='My pack'");
}

#[test]
fn usable_entries_survive_missing_assets_invalid_mime_keys_and_fifos() {
    let root = TestDir::new("icon-pack-bad-entries");
    let aliases = Aliases::from_sources([]);
    let path = pack(
        &root,
        "name='Work'\n[folders]\ndefault='default.svg'\nProjects='missing.svg'\n[extensions]\nrs='pipe.svg'\n[mime]\n'bad mime'='exact.png'\n'video/*'='video.webp'",
    );
    let fifo = path.join("pipe.svg");
    crate::backend::fifotest::mkfifo(&fifo);
    let asset_root = path.clone();
    assert!(crate::backend::fifotest::within("icon FIFO", move || {
        super::super::open_pack_asset(&asset_root, &fifo).is_none()
    }));
    let packs = discover(root.path(), &aliases);
    assert_eq!(packs.len(), 1);
    assert_eq!(
        packs[0].folder("Projects"),
        path.join("default.svg").to_str()
    );
    assert_eq!(packs[0].extension("main.rs"), None);
    assert_eq!(
        packs[0].mime("video/webm", &aliases),
        path.join("video.webp").to_str()
    );
}

#[test]
fn discover_caps_loaded_packs_deterministically() {
    let root = TestDir::new("icon-pack-cap");
    let aliases = Aliases::from_sources([]);
    for index in 0..(MAX_PACKS + 4) {
        let dir = root.join(&format!("icons/pack-{index:03}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(PACK), format!("name = 'Pack {index:03}'\n")).unwrap();
    }
    let packs = discover(root.path(), &aliases);
    assert_eq!(packs.len(), MAX_PACKS);
    assert_eq!(packs[0].id, "pack-000");
    assert_eq!(
        packs[MAX_PACKS - 1].id,
        format!("pack-{:03}", MAX_PACKS - 1)
    );
}

#[test]
fn discover_rejects_oversized_icons_directory_deterministically() {
    let root = TestDir::new("icon-pack-entries-cap");
    let aliases = Aliases::from_sources([]);
    let icons = root.join("icons");
    fs::create_dir_all(&icons).unwrap();
    let valid = icons.join("aaa-valid");
    fs::create_dir_all(&valid).unwrap();
    fs::write(valid.join(PACK), "name = 'Valid'\n").unwrap();
    for index in 0..(MAX_ENTRIES - 1) {
        fs::write(icons.join(format!("noise-{index:03}.txt")), "").unwrap();
    }
    assert_eq!(discover(root.path(), &aliases).len(), 1);
    fs::write(icons.join("noise-overflow.txt"), "").unwrap();
    assert!(discover(root.path(), &aliases).is_empty());
}
