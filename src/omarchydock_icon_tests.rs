use super::icon::{is_valid_icon, IconSite, ICON_MARK};
use super::*;
use crate::backend::testdir::TestDir;
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;

pub(super) const PACKAGED_FLEA: &str = "\
[Desktop Entry]
Type=Application
Name=Flea
Exec=flea --gui %u
Icon=com.thisisgm.flea
X-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo
StartupWMClass=com.thisisgm.flea
";

pub(super) const STANDALONE_FLEA: &str = "\
[Desktop Entry]
Type=Application
Name=Flea
Exec=/home/user/.local/bin/flea --gui %u
Icon=com.thisisgm.flea
X-Omarchy-Titlebar-Icon=com.thisisgm.flea-logo
StartupWMClass=com.thisisgm.flea
";

pub(super) const LEGACY_ICON_MARK: &str =
    "# Written by flea --default to keep Omarchy's dock icon.";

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

pub(super) fn sha256_hex(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(super) fn legacy_route_a(mark: &str, icon: &str) -> String {
    format!(
        "{mark}\n{}",
        PACKAGED_FLEA.replacen("\nIcon=com.thisisgm.flea\n", &format!("\nIcon={icon}\n"), 1)
    )
}

pub(super) fn legacy_route_b(base: &str, icon: &str) -> String {
    base.replacen(
        "\nIcon=com.thisisgm.flea\n",
        &format!("\n{ICON_MARK}\nIcon={icon}\n"),
        1,
    )
}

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
            system_data_dirs: vec![root.join("system-data")],
        };
        let fx = Self {
            root,
            program,
            site,
        };
        fx.write_rel(
            "system-data/applications/com.thisisgm.flea.desktop",
            PACKAGED_FLEA,
        );
        fx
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

    pub(super) fn seed_manifest(&self, base_for_manifest: &str) {
        let json = format!(
            "{{\"applications/com.thisisgm.flea.desktop\":\"{}\"}}\n",
            sha256_hex(base_for_manifest)
        );
        self.write_rel("data-home/flea/desktop-files.json", &json);
    }

    pub(super) fn seed_standalone(&self, content: &str) {
        self.seed_standalone_with_base(content, content);
    }

    pub(super) fn seed_standalone_with_base(&self, on_disk: &str, base_for_manifest: &str) {
        self.write_rel("data-home/applications/com.thisisgm.flea.desktop", on_disk);
        self.seed_manifest(base_for_manifest);
    }

    pub(super) fn target(&self) -> PathBuf {
        self.site.target_desktop()
    }

    pub(super) fn read_target(&self) -> String {
        fs::read_to_string(self.target()).unwrap()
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
fn fresh_claim_keeps_flea_icon_without_writing_desktop_override() {
    let f = IconFixture::new("folio\nchrome\n");
    assert_eq!(
        f.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert!(
        !f.target().exists(),
        "claim must not write Icon=folio override"
    );
    assert_eq!(f.claim().unwrap(), ALREADY_PINNED);
    assert!(!f.target().exists());
    assert_eq!(
        f.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert!(!f.target().exists());

    // Standalone desktop entry stays byte-for-byte intact with Icon=com.thisisgm.flea.
    let f2 = IconFixture::new("folio\nchrome\n");
    f2.seed_standalone(STANDALONE_FLEA);
    assert_eq!(
        f2.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert_eq!(f2.read_target(), STANDALONE_FLEA);
    assert_eq!(
        f2.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(f2.read_target(), STANDALONE_FLEA);
}

#[test]
fn legacy_route_a_marked_overrides_are_migrated_on_claim_and_removed_on_release() {
    for mark in [MARK, LEGACY_ICON_MARK] {
        // Already-pinned upgrading user with PR #1156 Route A override.
        let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
        f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
        f.write_rel(
            "data-home/applications/com.thisisgm.flea.desktop",
            &legacy_route_a(mark, "folio"),
        );

        assert_eq!(
            f.claim().unwrap(),
            "dock: already pinned; removed desktop icon override"
        );
        assert!(!f.target().exists() && !f.site.data_home.join("applications").exists());
        assert_eq!(f.claim().unwrap(), ALREADY_PINNED);

        // Fresh swap with no prior record preserves pre-existing Route A untouched through repeat claim and off.
        let f2 = IconFixture::new("folio\nchrome\n");
        let raw_fresh = legacy_route_a(mark, "folio");
        f2.write_rel(
            "data-home/applications/com.thisisgm.flea.desktop",
            &raw_fresh,
        );
        assert_eq!(
            f2.claim().unwrap(),
            "dock: com.thisisgm.flea pinned in place of folio"
        );
        assert_eq!(f2.read_target(), raw_fresh);
        assert_eq!(f2.claim().unwrap(), ALREADY_PINNED);
        assert_eq!(
            f2.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea"
        );
        assert_eq!(f2.read_target(), raw_fresh);

        // Release removes legacy Route A override when dock record proves replaced manager.
        let f3 = IconFixture::new("com.thisisgm.flea\nchrome\n");
        f3.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
        f3.write_rel(
            "data-home/applications/com.thisisgm.flea.desktop",
            &legacy_route_a(mark, "folio"),
        );
        assert_eq!(
            f3.release().unwrap(),
            "dock: restored folio in place of com.thisisgm.flea; removed desktop icon override"
        );
        assert!(!f3.target().exists());

        // Without default-dock.txt, release leaves legacy Route A file untouched.
        let f4 = IconFixture::new("folio\nchrome\n");
        let raw_a = legacy_route_a(mark, "folio");
        f4.write_rel("data-home/applications/com.thisisgm.flea.desktop", &raw_a);
        assert_eq!(f4.release().unwrap(), NO_RECORD);
        assert_eq!(f4.read_target(), raw_a);
    }
}

#[test]
fn legacy_route_b_standalone_override_is_migrated_back_to_flea_icon_on_claim_and_release() {
    let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
    f.seed_standalone_with_base(&legacy_route_b(STANDALONE_FLEA, "folio"), STANDALONE_FLEA);

    assert_eq!(
        f.claim().unwrap(),
        "dock: already pinned; restored desktop icon"
    );
    assert_eq!(f.read_target(), STANDALONE_FLEA);
    assert_eq!(f.claim().unwrap(), ALREADY_PINNED);

    // Release restores a legacy Route B override when dock record proves replaced manager.
    let f2 = IconFixture::new("com.thisisgm.flea\nchrome\n");
    f2.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
    f2.seed_standalone_with_base(&legacy_route_b(STANDALONE_FLEA, "folio"), STANDALONE_FLEA);
    assert_eq!(
        f2.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea; restored desktop icon"
    );
    assert_eq!(f2.read_target(), STANDALONE_FLEA);

    // Without default-dock.txt, release leaves Route B file untouched.
    let f3 = IconFixture::new("folio\nchrome\n");
    let raw_b = legacy_route_b(STANDALONE_FLEA, "folio");
    f3.seed_standalone_with_base(&raw_b, STANDALONE_FLEA);
    assert_eq!(f3.release().unwrap(), NO_RECORD);
    assert_eq!(f3.read_target(), raw_b);
}

#[test]
fn edited_legacy_route_a_and_route_b_desktop_files_are_preserved_on_claim_and_release() {
    for mark in [MARK, LEGACY_ICON_MARK] {
        let base_a = legacy_route_a(mark, "folio");
        for (label, content) in [
            (
                "route-a Name",
                base_a.replace("Name=Flea\n", "Name=My Flea\n"),
            ),
            (
                "route-a Exec",
                base_a.replace("Exec=flea --gui %u\n", "Exec=/opt/flea --gui %u\n"),
            ),
            ("route-a Icon", legacy_route_a(mark, "my-custom-icon")),
        ] {
            let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
            f.write_rel("data-home/applications/com.thisisgm.flea.desktop", &content);
            assert_eq!(f.claim().unwrap(), ALREADY_PINNED, "{label} claim");
            assert_eq!(f.read_target(), content, "{label} after claim");
            assert_eq!(f.release().unwrap(), NO_RECORD, "{label} release");
            assert_eq!(f.read_target(), content, "{label} after release");
        }
    }
    let base_b = legacy_route_b(STANDALONE_FLEA, "folio");
    for (label, content, with_manifest) in [
        (
            "route-b Icon",
            legacy_route_b(STANDALONE_FLEA, "my-custom-icon"),
            true,
        ),
        (
            "route-b Name",
            base_b.replace("Name=Flea\n", "Name=My Flea\n"),
            true,
        ),
        (
            "route-b Exec",
            base_b.replace("/home/user/.local/bin/flea", "/opt/my-flea"),
            true,
        ),
        ("route-b no manifest", base_b, false),
    ] {
        let f = IconFixture::new("com.thisisgm.flea\nchrome\n");
        if with_manifest {
            f.seed_standalone_with_base(&content, STANDALONE_FLEA);
        } else {
            f.write_rel("data-home/applications/com.thisisgm.flea.desktop", &content);
        }
        assert_eq!(f.claim().unwrap(), ALREADY_PINNED, "{label} claim");
        assert_eq!(f.read_target(), content, "{label} after claim");
        assert_eq!(f.release().unwrap(), NO_RECORD, "{label} release");
        assert_eq!(f.read_target(), content, "{label} after release");
    }
}

#[test]
fn foreign_desktop_file_and_symlinks_are_never_overwritten_or_deleted() {
    let f = IconFixture::new("folio\nchrome\n");
    let custom = "[Desktop Entry]\nName=Custom Flea\nIcon=my-custom-icon\n";
    f.write_rel("data-home/applications/com.thisisgm.flea.desktop", custom);

    assert_eq!(
        f.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert_eq!(f.read_target(), custom);
    assert_eq!(
        f.release().unwrap(),
        "dock: restored folio in place of com.thisisgm.flea"
    );
    assert_eq!(f.read_target(), custom);

    // Symlink target must never be followed or mutated, even if target carries legacy mark.
    let f2 = IconFixture::new("folio\nchrome\n");
    let victim = f2
        .root
        .file("victim.desktop", &legacy_route_a(MARK, "folio"));
    f2.root.dir("data-home/applications");
    symlink(&victim, f2.target()).unwrap();
    assert_eq!(
        f2.claim().unwrap(),
        "dock: com.thisisgm.flea pinned in place of folio"
    );
    assert!(fs::symlink_metadata(f2.target()).unwrap().is_symlink());
    assert!(fs::read_to_string(&victim).unwrap().contains("Icon=folio"));
    f2.release().unwrap();
    assert!(fs::symlink_metadata(f2.target()).unwrap().is_symlink());

    // Validator rejects empty/control/newline icons cleanly.
    assert!(!is_valid_icon("") && !is_valid_icon("a\nb") && !is_valid_icon("a\x00b"));
}

#[test]
fn non_omarchy_personal_pin_and_failed_swap_behave_safely() {
    let mut f = IconFixture::new("folio\n");
    f.program = f.root.join("missing-dock");
    assert_eq!(f.claim().unwrap(), SKIPPED);
    assert!(!f.target().exists());

    // Personal Flea pin without dock record preserves legacy Route A file untouched.
    let f2 = IconFixture::new("com.thisisgm.flea\nchrome\n");
    let raw_a = legacy_route_a(MARK, "folio");
    f2.write_rel("data-home/applications/com.thisisgm.flea.desktop", &raw_a);
    assert_eq!(f2.claim().unwrap(), ALREADY_PINNED);
    assert_eq!(f2.read_target(), raw_a);

    // Failed dock swap leaves no override behind.
    let f3 = IconFixture::new("folio\nchrome\n");
    f3.root.file("fail-write", "");
    assert!(f3.claim().is_err());
    assert!(!f3.target().exists());

    // Manual unpin of Flea: legacy 2-line record removes unmodified Route A; 0.7.0+ record preserves it.
    let f4 = IconFixture::new("chrome\n");
    f4.write_rel("state/flea/default-dock.txt", &format!("{MARK}\nfolio\n"));
    f4.write_rel(
        "data-home/applications/com.thisisgm.flea.desktop",
        &legacy_route_a(MARK, "folio"),
    );
    let rel = f4.release().unwrap();
    assert!(rel.contains("no longer pinned") && rel.contains("removed desktop icon override"));
    assert!(!f4.target().exists());
}
