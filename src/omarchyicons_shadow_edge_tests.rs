use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;

const STATIC_ICON: &[u8] = include_bytes!("../packaging/com.thisisgm.flea.svg");
const STATIC_LOGO: &[u8] = include_bytes!("../packaging/com.thisisgm.flea-logo.svg");
const ICON_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea.svg";
const LOGO_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg";

// Configurable Omarchy symlink helper supporting partial failure, 0-link, and 1-link draws.
const CONFIGURABLE_HELPER: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
printf '%s\n' "${OMARCHY_PATH-}" >> "$root/calls"
links="$root/home/.local/share/icons/hicolor/scalable/apps"
current="$root/home/.local/state/omarchy/current/icons"
mkdir -p "$links" "$current"
if [ -e "$root/partial-fail-omarchy" ]; then
  printf '<svg/>' > "$current/com.thisisgm.flea.svg"
  ln -sfn "$current/com.thisisgm.flea.svg" "$links/com.thisisgm.flea.svg"
  exit 27
fi
if [ -e "$root/partial-fail-foreign" ]; then
  ln -sfn "$root/foreign-icon.svg" "$links/com.thisisgm.flea.svg"
  exit 27
fi
if [ -e "$root/draw-none" ]; then
  exit 0
fi
if [ -e "$root/draw-one" ]; then
  if [ -f "$root/home/.config/omarchy/icons/papercraft/com.thisisgm.flea.svg.tpl" ]; then
    printf '<svg/>' > "$current/com.thisisgm.flea.svg"
    if [ ! -e "$links/com.thisisgm.flea.svg" ]; then
      ln -sfn "$current/com.thisisgm.flea.svg" "$links/com.thisisgm.flea.svg"
    fi
  fi
  exit 0
fi
for name in com.thisisgm.flea.svg com.thisisgm.flea-logo.svg; do
  if [ -f "$root/home/.config/omarchy/icons/papercraft/${name}.tpl" ]; then
    printf '<svg/>' > "$current/$name"
    if [ ! -e "$links/$name" ]; then
      ln -sfn "$current/$name" "$links/$name"
    fi
  else
    rm -f "$current/$name"
    if [ -L "$links/$name" ] && [ "$(readlink "$links/$name")" = "$current/$name" ]; then
      rm -f "$links/$name"
    fi
  fi
done
"#;

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn seed_standalone(fx: &Fixture, icon_bytes: &[u8], logo_bytes: &[u8]) {
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
    fs::write(&icon_path, icon_bytes).unwrap();
    fs::write(&logo_path, logo_bytes).unwrap();
    let manifest_dir = fx.data().join("flea");
    fs::create_dir_all(&manifest_dir).unwrap();
    let manifest = format!(
        "{{\"{ICON_REL}\":\"{}\",\"{LOGO_REL}\":\"{}\"}}\n",
        sha256_hex(icon_bytes),
        sha256_hex(logo_bytes)
    );
    fs::write(manifest_dir.join("desktop-files.json"), manifest).unwrap();
}

#[test]
fn partial_helper_failure_reconciles_omarchy_link_and_preserves_foreign_link_with_stash() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx
        .root
        .script("omarchy-theme-set-icons", CONFIGURABLE_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);

    // Helper creates link #1 pointing to Omarchy current icons, then exits 27.
    fx.root.file("partial-fail-omarchy", "");
    let err = fx.claim().unwrap_err();
    assert!(err.contains("exit status: 27"), "{err}");
    assert!(!err.contains("rollback failed"), "{err}");
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert!(!fx.state().join("shadowed-icons").exists());

    // Helper plants a foreign symlink at slot #1 and exits 27: foreign symlink stays, stash kept, rollback error reported.
    fs::remove_file(fx.root.join("partial-fail-omarchy")).unwrap();
    fx.root.file("foreign-icon.svg", "<svg/>");
    fx.root.file("partial-fail-foreign", "");
    let err2 = fx.claim().unwrap_err();
    assert!(
        err2.contains("exit status: 27") && err2.contains("rollback failed"),
        "{err2}"
    );
    assert!(
        icon_path.is_symlink(),
        "foreign symlink must not be unlinked"
    );
    assert_eq!(
        fs::read(fx.state().join("shadowed-icons/com.thisisgm.flea.svg")).unwrap(),
        STATIC_ICON
    );
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert!(!fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg")
        .exists());
}

#[test]
fn second_file_clear_error_rolls_back_first_file_with_zero_lost_stash() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx
        .root
        .script("omarchy-theme-set-icons", CONFIGURABLE_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);

    // Obstruct the second icon's stash slot with a non-empty directory so stashing SVG #2 fails after SVG #1 clears.
    let blocker = fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg/blocker");
    fs::create_dir_all(&blocker).unwrap();

    let err = fx.claim().unwrap_err();
    assert!(err.contains("could not be written"), "{err}");
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert!(!fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea.svg")
        .exists());
    assert_eq!(fx.calls(), 0);
}

#[test]
fn off_without_helper_stays_retryable_and_restores_both_svgs_when_helper_returns() {
    let mut fx = Fixture::new(&["papercraft"]);
    let helper = fx
        .root
        .script("omarchy-theme-set-icons", CONFIGURABLE_HELPER);
    fx.program = helper.clone();
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);

    fx.claim().unwrap();
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    // Helper unavailable during first and second off: record and both stashes stay intact.
    fx.program = fx.root.join("missing-helper");
    let first_off = fx.release().unwrap();
    assert!(first_off.contains("not installed"), "{first_off}");
    assert!(fx.record().is_file(), "record must remain retryable");
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea.svg")
        .is_file());
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg")
        .is_file());
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    let second_off = fx.release().unwrap();
    assert!(second_off.contains("not installed"), "{second_off}");
    assert!(fx.record().is_file());
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea.svg")
        .is_file());
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg")
        .is_file());

    // Helper returns: retry removes links, restores BOTH static SVGs, and clears record and stashes.
    fx.program = helper;
    fx.release().unwrap();
    assert!(!fx.record().exists());
    assert!(!fx.state().join("shadowed-icons").exists());
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
}

#[test]
fn unreadable_manifest_and_upgraded_digest_mismatch_preserve_backup_stash() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx
        .root
        .script("omarchy-theme-set-icons", CONFIGURABLE_HELPER);
    let old_icon = b"<svg><!-- old v1 --></svg>\n";
    seed_standalone(&fx, old_icon, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    let manifest_path = fx.data().join("flea/desktop-files.json");

    fx.claim().unwrap();
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    // Unreadable manifest during original switch reports pending recovery and preserves both stashes.
    fs::write(&manifest_path, "{broken json").unwrap();
    fx.root.file("icons.name", "original\n");
    fs::remove_file(&icon_path).unwrap();
    fs::remove_file(&logo_path).unwrap();
    let orig_err = fx.sync().unwrap_err();
    assert!(
        orig_err.contains("pending recovery")
            && orig_err.contains("unreadable")
            && orig_err.contains("shadowed-icons"),
        "{orig_err}"
    );
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea.svg")
        .is_file());
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg")
        .is_file());
    assert!(!icon_path.exists() && !logo_path.exists());

    // Upgraded manifest digest matching NEITHER stashed old_icon NOR embedded STATIC_ICON:
    // refuses to write stale bytes, preserves backup stash, and reports mismatch.
    let future_digest = sha256_hex(b"<svg><!-- future v3 --></svg>\n");
    fs::write(
        &manifest_path,
        format!(
            "{{\"{ICON_REL}\":\"{future_digest}\",\"{LOGO_REL}\":\"{}\"}}\n",
            sha256_hex(STATIC_LOGO)
        ),
    )
    .unwrap();
    let err = fx.sync().unwrap_err();
    assert!(
        err.contains("kept backup") && err.contains("com.thisisgm.flea.svg"),
        "{err}"
    );
    assert!(!icon_path.exists(), "must never publish stale bytes");
    assert_eq!(
        fs::read(fx.state().join("shadowed-icons/com.thisisgm.flea.svg")).unwrap(),
        old_icon
    );
    assert!(logo_path.is_file() && fs::read(&logo_path).unwrap() == STATIC_LOGO);
}

#[test]
fn successful_helper_drawing_zero_or_one_link_restores_missing_static_without_redraw_loops() {
    // 1. Helper exits 0 drawing 0 links -> both static icons restored and subsequent sync is a no-op.
    let mut fx0 = Fixture::new(&["papercraft"]);
    fx0.program = fx0
        .root
        .script("omarchy-theme-set-icons", CONFIGURABLE_HELPER);
    seed_standalone(&fx0, STATIC_ICON, STATIC_LOGO);
    fx0.root.file("draw-none", "");
    fx0.sync().unwrap();
    let calls0 = fx0.calls();
    assert_eq!(calls0, 1);
    assert_eq!(fs::read(fx0.data().join(ICON_REL)).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(fx0.data().join(LOGO_REL)).unwrap(), STATIC_LOGO);
    assert!(!fx0.state().join("shadowed-icons").exists());
    assert_eq!(fx0.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx0.calls(), calls0, "must not repeat futile redraws");

    // 2. Helper exits 0 drawing 1 of 2 links -> link #1 stays, static #2 restored, next sync is no-op.
    let mut fx1 = Fixture::new(&["papercraft"]);
    fx1.program = fx1
        .root
        .script("omarchy-theme-set-icons", CONFIGURABLE_HELPER);
    seed_standalone(&fx1, STATIC_ICON, STATIC_LOGO);
    fx1.root.file("draw-one", "");
    fx1.sync().unwrap();
    assert_eq!(fx1.calls(), 1);
    assert!(fx1.data().join(ICON_REL).is_symlink());
    assert!(fx1.data().join(LOGO_REL).is_file() && !fx1.data().join(LOGO_REL).is_symlink());
    assert_eq!(fs::read(fx1.data().join(LOGO_REL)).unwrap(), STATIC_LOGO);
    assert!(fx1
        .state()
        .join("shadowed-icons/com.thisisgm.flea.svg")
        .is_file());
    assert!(!fx1
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg")
        .exists());
    assert_eq!(fx1.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx1.calls(), 1, "1-of-2 draw must settle without looping");

    // When Omarchy updates icons.revision (theme change) and helper now draws both, sync retries cleanly.
    fs::remove_file(fx1.root.join("draw-one")).unwrap();
    fx1.root.file("icons.revision", "rev-2\n");
    fx1.sync().unwrap();
    assert_eq!(fx1.calls(), 2);
    assert!(fx1.data().join(LOGO_REL).is_symlink());

    // 3. Dangling foreign symlink at hicolor slot is never unlinked or adopted.
    let mut fx2 = Fixture::new(&["papercraft"]);
    fx2.program = fx2
        .root
        .script("omarchy-theme-set-icons", CONFIGURABLE_HELPER);
    seed_standalone(&fx2, STATIC_ICON, STATIC_LOGO);
    let icon2 = fx2.data().join(ICON_REL);
    fs::remove_file(&icon2).unwrap();
    symlink(fx2.root.join("nonexistent-custom.svg"), &icon2).unwrap();
    fx2.sync().unwrap();
    assert_eq!(
        fs::read_link(&icon2).unwrap(),
        fx2.root.join("nonexistent-custom.svg")
    );
}
