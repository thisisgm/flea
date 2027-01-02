use super::icon::{
    apply_route_a, apply_route_b, desktop_entry_icon, is_valid_icon, resolve_replaced_icon,
    IconSite, ICON_MARK,
};
use super::*;
use crate::backend::testdir::TestDir;
use sha2::{Digest, Sha256};

pub(super) const PACKAGED_FLEA: &str = concat!(
    "[Desktop Entry]\n",
    "Type=Application\n",
    "Name=Flea\n",
    "Exec=flea --gui %u\n",
    "Icon=com.thisisgm.flea\n",
    "X-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo\n",
    "StartupWMClass=com.thisisgm.flea\n",
);

pub(super) const STANDALONE_FLEA: &str = concat!(
    "[Desktop Entry]\n",
    "Type=Application\n",
    "Name=Flea\n",
    "Exec=/home/user/.local/bin/flea --gui %u\n",
    "Icon=com.thisisgm.flea\n",
    "X-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo\n",
    "StartupWMClass=com.thisisgm.flea\n",
);

const FAKE_DOCK: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
verb=$1
shift
case "$verb:$#" in
    pinned:0) /bin/cat "$root/pins" ;;
    pinned:*)
        test ! -e "$root/fail-write" || exit 24
        test ! -e "$root/ignore-write" || exit 0
        printf '%s\n' "$@" > "$root/pins"
        ;;
    *) exit 2 ;;
esac
"#;

pub(super) struct IconFixture {
    pub(super) root: TestDir,
    pub(super) program: PathBuf,
    pub(super) site: IconSite,
}

impl IconFixture {
    pub(super) fn new(pins: &str) -> Self {
        let root = TestDir::new("omarchy-dock-icon");
        root.file("pins", pins);
        let program = root.script("omarchy-dock", FAKE_DOCK);
        let site = IconSite {
            data_home: root.join("data-home"),
            system_data_dirs: vec![root.join("sys-data")],
        };
        Self {
            root,
            program,
            site,
        }
    }

    pub(super) fn state_dir(&self) -> PathBuf {
        self.root.join("state/flea")
    }

    pub(super) fn write_rel(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();
        path
    }

    pub(super) fn seed_packaged(&self, content: &str) {
        self.write_rel("sys-data/applications/com.thisisgm.flea.desktop", content);
    }

    pub(super) fn seed_standalone(&self, content: &str) {
        self.write_rel("data-home/applications/com.thisisgm.flea.desktop", content);
        let digest = format!("{:x}", Sha256::digest(content.as_bytes()));
        self.write_rel(
            "data-home/flea/desktop-files.json",
            &format!("{{\"applications/com.thisisgm.flea.desktop\":\"{digest}\"}}\n"),
        );
    }

    pub(super) fn target(&self) -> PathBuf {
        self.site.target_desktop()
    }

    pub(super) fn claim(&self) -> Result<String, String> {
        let dir = self.state_dir();
        let site = self.site.clone();
        claim_with_site_before(
            &self.program,
            move || Ok(dir),
            move || Ok(Some(site)),
            Instant::now() + DOCK_DEFAULT_BUDGET,
        )
    }

    pub(super) fn release(&self) -> Result<String, String> {
        release_with_site_before(
            &self.program,
            &self.state_dir(),
            Some(&self.site),
            Instant::now() + DOCK_DEFAULT_BUDGET,
        )
    }
}

#[test]
fn icon_parser_and_resolution_follow_desktop_entry_and_fallback() {
    let f = IconFixture::new("folio\n");
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folio");
    assert_eq!(
        resolve_replaced_icon(&f.site, "org.gnome.Nautilus.desktop"),
        "org.gnome.Nautilus"
    );

    f.write_rel(
        "sys-data/applications/folio.desktop",
        "[Other]\nIcon=wrong\n[Desktop Entry]\nName=Folio\nIcon=folder-omarchy\n[Desktop Action new]\nIcon=also-wrong\n",
    );
    assert_eq!(resolve_replaced_icon(&f.site, "folio"), "folder-omarchy");

    f.write_rel(
        "sys-data/applications/org.gnome.Nautilus.desktop",
        "[Desktop Entry]\nIcon=bad\x07icon\n",
    );
    assert_eq!(
        resolve_replaced_icon(&f.site, "org.gnome.Nautilus"),
        "org.gnome.Nautilus"
    );
    assert_eq!(
        desktop_entry_icon("[Desktop Entry]\nIcon=  my-folder  \n"),
        Some("my-folder")
    );
    assert!(!is_valid_icon(""));
    assert!(!is_valid_icon("a\nb"));
    assert!(!is_valid_icon("a\x00b"));
    assert!(apply_route_a(PACKAGED_FLEA, "bad\nicon").is_none());
    let no_nl = "[Desktop Entry]\nIcon=com.thisisgm.flea";
    let wrapped = apply_route_b(no_nl, "folio").unwrap();
    assert_eq!(wrapped, format!("[Desktop Entry]\n{ICON_MARK}\nIcon=folio"));
}

#[test]
fn route_a_system_package_claim_idempotent_upgrade_and_release() {
    let f = IconFixture::new("folio\nchrome\n");
    f.seed_packaged(PACKAGED_FLEA);
    f.write_rel(
        "sys-data/applications/folio.desktop",
        "[Desktop Entry]\nType=Application\nIcon=folio\n",
    );

    let out = f.claim().unwrap();
    assert_eq!(
        out,
        "dock: com.thisisgm.flea pinned in place of folio (icon: folio)"
    );
    let written = fs::read_to_string(f.target()).unwrap();
    assert!(written.starts_with(&format!("{MARK}\n")));
    assert!(written.contains("\nIcon=folio\n"));
    assert!(written.contains("\nX-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo\n"));
    assert!(!written.contains("\nIcon=com.thisisgm.flea\n"));

    let before = fs::metadata(f.target()).unwrap().modified().unwrap();
    assert_eq!(f.claim().unwrap(), ALREADY_PINNED);
    assert_eq!(
        fs::metadata(f.target()).unwrap().modified().unwrap(),
        before
    );

    // Packaged entry updates propagate on repeat claim.
    let updated = PACKAGED_FLEA.replace("Name=Flea", "Name=Flea Files");
    f.seed_packaged(&updated);
    assert_eq!(f.claim().unwrap(), "dock: already pinned (icon: folio)");
    let refreshed = fs::read_to_string(f.target()).unwrap();
    assert!(refreshed.contains("Name=Flea Files\n"));
    assert!(refreshed.contains("\nIcon=folio\n"));

    let rel = f.release().unwrap();
    assert_eq!(
        rel,
        "dock: restored folio in place of com.thisisgm.flea; removed desktop icon override"
    );
    assert!(!f.target().exists());
    assert!(!f.site.data_home.join("applications").exists());
}

#[test]
fn route_a_upgrading_user_with_existing_record_gets_folder_icon() {
    let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f.seed_packaged(PACKAGED_FLEA);
    f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));

    assert_eq!(f.claim().unwrap(), "dock: already pinned (icon: folio)");
    let written = fs::read_to_string(f.target()).unwrap();
    assert!(written.starts_with(&format!("{MARK}\n")));
    assert!(written.contains("\nIcon=folio\n"));
    assert_eq!(f.claim().unwrap(), ALREADY_PINNED);
}

#[test]
fn route_b_standalone_install_overrides_idempotently_and_restores_exact_bytes() {
    let f = IconFixture::new("folio\nchrome\n");
    f.seed_standalone(STANDALONE_FLEA);

    let out = f.claim().unwrap();
    assert_eq!(
        out,
        "dock: com.thisisgm.flea pinned in place of folio (icon: folio)"
    );
    let written = fs::read_to_string(f.target()).unwrap();
    assert!(!written.starts_with(MARK));
    assert!(written.contains(&format!("{ICON_MARK}\nIcon=folio\n")));
    assert!(written.contains("X-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo\n"));

    let before = fs::metadata(f.target()).unwrap().modified().unwrap();
    assert_eq!(f.claim().unwrap(), ALREADY_PINNED);
    assert_eq!(
        fs::metadata(f.target()).unwrap().modified().unwrap(),
        before
    );

    // Release returns byte-for-byte to original standalone desktop entry.
    let rel = f.release().unwrap();
    assert_eq!(
        rel,
        "dock: restored folio in place of com.thisisgm.flea; restored desktop icon"
    );
    assert_eq!(fs::read_to_string(f.target()).unwrap(), STANDALONE_FLEA);
    assert_eq!(f.release().unwrap(), NO_RECORD);
}

#[test]
fn foreign_desktop_file_and_symlinks_are_never_overwritten_or_deleted() {
    let f = IconFixture::new("folio\nchrome\n");
    let custom = "[Desktop Entry]\nName=Custom Flea\nIcon=my-custom-icon\n";
    f.write_rel("data-home/applications/com.thisisgm.flea.desktop", custom);

    let out = f.claim().unwrap();
    assert!(out.contains("pinned in place of folio"), "{out}");
    assert!(out.contains("left ") && out.contains("alone"), "{out}");
    assert_eq!(fs::read_to_string(f.target()).unwrap(), custom);
    assert_eq!(
        f.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(fs::read_to_string(f.target()).unwrap(), custom);

    // Symlink target must never be followed or mutated.
    let f2 = IconFixture::new("folio\nchrome\n");
    let victim = f2.root.file("victim.desktop", PACKAGED_FLEA);
    f2.root.dir("data-home/applications");
    std::os::unix::fs::symlink(&victim, f2.target()).unwrap();
    let out2 = f2.claim().unwrap();
    assert!(out2.contains("alone"), "{out2}");
    assert_eq!(fs::read_to_string(&victim).unwrap(), PACKAGED_FLEA);
    assert!(fs::symlink_metadata(f2.target())
        .unwrap()
        .file_type()
        .is_symlink());
    f2.release().unwrap();
    assert!(fs::symlink_metadata(f2.target())
        .unwrap()
        .file_type()
        .is_symlink());

    // Symlinked desktop-files.json must never be followed; target treated as foreign.
    let f3 = IconFixture::new("folio\nchrome\n");
    f3.write_rel(
        "data-home/applications/com.thisisgm.flea.desktop",
        STANDALONE_FLEA,
    );
    let digest = format!("{:x}", Sha256::digest(STANDALONE_FLEA.as_bytes()));
    let real_manifest = f3.write_rel(
        "outside-manifest.json",
        &format!("{{\"applications/com.thisisgm.flea.desktop\":\"{digest}\"}}\n"),
    );
    fs::create_dir_all(f3.root.join("data-home/flea")).unwrap();
    std::os::unix::fs::symlink(
        &real_manifest,
        f3.root.join("data-home/flea/desktop-files.json"),
    )
    .unwrap();
    let out3 = f3.claim().unwrap();
    assert!(out3.contains("alone"), "{out3}");
    assert_eq!(fs::read_to_string(f3.target()).unwrap(), STANDALONE_FLEA);
}

#[test]
fn non_omarchy_personal_pin_failed_swap_and_manual_unpin_behave_safely() {
    // Non-Omarchy (missing omarchy-dock): never writes override.
    let f = IconFixture::new("folio\n");
    f.seed_packaged(PACKAGED_FLEA);
    let absent = f.root.join("missing-dock");
    let dir = f.state_dir();
    let site = f.site.clone();
    let res = claim_with_site_before(
        &absent,
        move || Ok(dir),
        move || Ok(Some(site)),
        Instant::now() + DOCK_DEFAULT_BUDGET,
    )
    .unwrap();
    assert_eq!(res, SKIPPED);
    assert!(!f.target().exists());

    // Personal Flea pin without replaced default record: never writes override.
    let f2 = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f2.seed_packaged(PACKAGED_FLEA);
    assert_eq!(f2.claim().unwrap(), ALREADY_PINNED);
    assert!(!f2.target().exists());

    // Failed dock swap: leaves no stale desktop icon override behind.
    let f3 = IconFixture::new("folio\nchrome\n");
    f3.seed_packaged(PACKAGED_FLEA);
    f3.root.file("fail-write", "");
    assert!(f3.claim().is_err());
    assert!(!f3.target().exists());

    // Manual unpin of Flea: release still removes Route A override.
    let f4 = IconFixture::new("folio\nchrome\n");
    f4.seed_packaged(PACKAGED_FLEA);
    f4.claim().unwrap();
    assert!(f4.target().is_file());
    f4.root.file("pins", "chrome\n");
    let rel = f4.release().unwrap();
    assert!(rel.contains("no longer pinned") && rel.contains("removed desktop icon override"));
    assert!(!f4.target().exists());

    // Manual dock restore + removed record: release still restores Route B override.
    let f5 = IconFixture::new("folio\nchrome\n");
    f5.seed_standalone(STANDALONE_FLEA);
    f5.claim().unwrap();
    fs::remove_file(f5.state_dir().join(RECORD)).unwrap();
    let rel5 = f5.release().unwrap();
    assert_eq!(rel5, "dock: restored desktop icon");
    assert_eq!(fs::read_to_string(f5.target()).unwrap(), STANDALONE_FLEA);
}
