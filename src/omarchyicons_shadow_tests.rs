use super::*;
use crate::backend::fifotest::{mkfifo, within};
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;

const STATIC_ICON: &[u8] = include_bytes!("../packaging/com.thisisgm.flea.svg");
const STATIC_LOGO: &[u8] = include_bytes!("../packaging/com.thisisgm.flea-logo.svg");
const ICON_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea.svg";
const LOGO_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg";

// Stub omarchy-theme-set-icons that mirrors Omarchy's symlink-unless-present behavior.
const OMARCHY_SYMLINK_HELPER: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
printf '%s\n' "${OMARCHY_PATH-}" >> "$root/calls"
test ! -e "$root/fail-helper" || exit 27
links="$root/home/.local/share/icons/hicolor/scalable/apps"
current="$root/home/.local/state/omarchy/current/icons"
mkdir -p "$links" "$current"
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

fn seed_standalone_icons(fx: &Fixture, icon_bytes: &[u8], logo_bytes: &[u8]) {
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
fn standalone_hicolor_shadow_is_cleared_for_omarchy_symlink_and_restored_on_off() {
    let mut fx = Fixture::new(&["papercraft", "arcade"]);
    fx.program = fx
        .root
        .script("omarchy-theme-set-icons", OMARCHY_SYMLINK_HELPER);
    seed_standalone_icons(&fx, STATIC_ICON, STATIC_LOGO);

    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    assert!(icon_path.is_file() && !icon_path.is_symlink());

    // Claim clears the standalone shadowing regular files so Omarchy creates symlinks.
    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 4 templates (papercraft, arcade)"
    );
    assert!(
        icon_path.is_symlink(),
        "Omarchy symlink must replace shadow"
    );
    assert!(
        logo_path.is_symlink(),
        "Omarchy logo symlink must replace shadow"
    );
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 1);

    // Off removes templates, Omarchy drops symlinks, and Flea restores exact standalone icons.
    assert_eq!(fx.release().unwrap(), "icons: removed 4 templates");
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert!(!fx.state().join("shadowed-icons").exists());
}

#[test]
fn foreign_user_hicolor_icon_and_symlinks_are_never_clobbered() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx
        .root
        .script("omarchy-theme-set-icons", OMARCHY_SYMLINK_HELPER);
    seed_standalone_icons(&fx, STATIC_ICON, STATIC_LOGO);

    // User customized com.thisisgm.flea.svg: digest mismatches desktop-files.json.
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    let custom = b"<svg><!-- user custom icon --></svg>\n";
    fs::write(&icon_path, custom).unwrap();

    fx.claim().unwrap();
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), custom);
    assert!(
        logo_path.is_symlink(),
        "unchanged standalone logo still clears"
    );

    fx.release().unwrap();
    assert_eq!(fs::read(&icon_path).unwrap(), custom);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);

    // FIFO or symlinked desktop-files.json must never block or be followed.
    let fx2 = Fixture::new(&["papercraft"]);
    let icon2 = fx2.data().join(ICON_REL);
    fs::create_dir_all(icon2.parent().unwrap()).unwrap();
    mkfifo(&icon2);
    fs::create_dir_all(fx2.data().join("flea")).unwrap();
    fs::write(
        fx2.data().join("flea/desktop-files.json"),
        format!("{{\"{ICON_REL}\":\"{}\"}}\n", sha256_hex(STATIC_ICON)),
    )
    .unwrap();
    let site2 = fx2.site();
    let line = within("claim with FIFO hicolor icon", move || {
        claim_with(&site2, Mode::Explicit).unwrap()
    });
    assert!(line.contains("installed 2 templates"), "{line}");
    assert!(fs::symlink_metadata(&icon2).is_ok());

    let fx3 = Fixture::new(&["papercraft"]);
    let icon3 = fx3.data().join(ICON_REL);
    fs::create_dir_all(icon3.parent().unwrap()).unwrap();
    fs::write(&icon3, STATIC_ICON).unwrap();
    let outside = fx3.root.file(
        "outside-manifest.json",
        &format!("{{\"{ICON_REL}\":\"{}\"}}\n", sha256_hex(STATIC_ICON)),
    );
    fs::create_dir_all(fx3.data().join("flea")).unwrap();
    symlink(&outside, fx3.data().join("flea/desktop-files.json")).unwrap();
    fx3.claim().unwrap();
    assert!(icon3.is_file() && !icon3.is_symlink());
}

#[test]
fn original_set_keeps_standalone_icon_and_restores_after_switch() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx
        .root
        .script("omarchy-theme-set-icons", OMARCHY_SYMLINK_HELPER);
    seed_standalone_icons(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);

    // On original set, explicit claim installs templates but does NOT delete the static icon.
    fx.root.file("icons.name", "original\n");
    fx.claim().unwrap();
    assert!(icon_path.is_file() && !icon_path.is_symlink());

    // Switching to papercraft causes sync to clear shadow and invoke helper -> symlink appears.
    fx.root.file("icons.name", "papercraft\n");
    assert!(fx.sync().unwrap().contains("synced 2 templates"));
    assert!(icon_path.is_symlink());

    // Switching back to original while links still exist surfaces pending recovery and keeps stashes.
    let logo_path = fx.data().join(LOGO_REL);
    fx.root.file("icons.name", "original\n");
    let err_both = fx.sync().unwrap_err();
    assert!(
        err_both.contains("pending recovery")
            && err_both.contains("still links to Omarchy")
            && err_both.contains("shadowed-icons"),
        "{err_both}"
    );
    assert!(icon_path.is_symlink() && logo_path.is_symlink());
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea.svg")
        .is_file());
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg")
        .is_file());

    // Drop only the first link: first restores, second stash still reports pending recovery until dropped.
    fs::remove_file(&icon_path).unwrap();
    let err_one = fx.sync().unwrap_err();
    assert!(
        err_one.contains("pending recovery") && err_one.contains("com.thisisgm.flea-logo.svg"),
        "{err_one}"
    );
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert!(!fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea.svg")
        .exists());
    assert!(fx
        .state()
        .join("shadowed-icons/com.thisisgm.flea-logo.svg")
        .is_file());

    fs::remove_file(&logo_path).unwrap();
    assert_eq!(fx.sync().unwrap(), OTHER_SET);
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert!(!fx.state().join("shadowed-icons").exists());
}

#[test]
fn helper_failure_rolls_back_cleared_standalone_shadow_and_upgrade_restores_new_digest() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx
        .root
        .script("omarchy-theme-set-icons", OMARCHY_SYMLINK_HELPER);
    let old_icon = b"<svg><!-- old standalone v1 --></svg>\n";
    seed_standalone_icons(&fx, old_icon, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);

    // Failed helper rolls back the removed standalone shadow byte-for-byte.
    fx.root.file("fail-helper", "");
    assert!(fx.claim().unwrap_err().contains("exit status: 27"));
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), old_icon);
    assert!(!fx.state().join("shadowed-icons").exists());

    // Succeeding claim clears shadow; simulated install.sh upgrade updates manifest digest to current STATIC_ICON.
    fs::remove_file(fx.root.join("fail-helper")).unwrap();
    fx.claim().unwrap();
    assert!(icon_path.is_symlink());
    fs::write(
        fx.data().join("flea/desktop-files.json"),
        format!(
            "{{\"{ICON_REL}\":\"{}\",\"{LOGO_REL}\":\"{}\"}}\n",
            sha256_hex(STATIC_ICON),
            sha256_hex(STATIC_LOGO)
        ),
    )
    .unwrap();

    // Off restores the upgraded STATIC_ICON matching the updated manifest digest.
    fx.release().unwrap();
    assert!(icon_path.is_file() && !icon_path.is_symlink());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
}
