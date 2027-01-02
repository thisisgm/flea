use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;

const STATIC_ICON: &[u8] = include_bytes!("../packaging/com.thisisgm.flea.svg");
const STATIC_LOGO: &[u8] = include_bytes!("../packaging/com.thisisgm.flea-logo.svg");
const ICON_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea.svg";
const LOGO_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg";

const RETRY_HELPER: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
printf '%s\n' "${OMARCHY_PATH-}" >> "$root/calls"
links="$root/home/.local/share/icons/hicolor/scalable/apps"
current="$root/home/.local/state/omarchy/current/icons"
mkdir -p "$links" "$current"
if [ -e "$root/exit-zero-foreign" ]; then
  ln -sfn "$root/foreign-icon.svg" "$links/com.thisisgm.flea.svg"
  exit 0
fi
for name in com.thisisgm.flea.svg com.thisisgm.flea-logo.svg; do
  if [ -f "$root/home/.config/omarchy/icons/papercraft/${name}.tpl" ] \
    || [ -f "$root/home/.config/omarchy/icons/papercraft/${name}" ] \
    || [ -f "$root/system/icons/papercraft/${name}.tpl" ]; then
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
fn blocked_explicit_claim_retry_skips_redundant_redraw_and_recovers_once_clear() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx.root.script("omarchy-theme-set-icons", RETRY_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    let stash_icon = fx.state().join("shadowed-icons/com.thisisgm.flea.svg");

    fx.claim().unwrap();
    assert_eq!(fx.calls(), 1);
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    // Leave dock missing and logo restored static; helper plants live foreign dock link.
    fs::remove_file(&icon_path).unwrap();
    fs::remove_file(&logo_path).unwrap();
    fs::write(&logo_path, STATIC_LOGO).unwrap();
    let foreign_bytes = b"<svg><!-- foreign dock occupant --></svg>\n";
    let foreign_target = fx.root.join("foreign-icon.svg");
    fs::write(&foreign_target, foreign_bytes).unwrap();
    fx.root.file("exit-zero-foreign", "");

    let err_sync = fx.sync().unwrap_err();
    assert!(err_sync.contains("pending recovery"), "{err_sync}");
    assert_eq!(fx.calls(), 2);
    assert_eq!(fs::read_link(&icon_path).unwrap(), foreign_target);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert_eq!(fs::read(&stash_icon).unwrap(), STATIC_ICON);

    // Repeating explicit claim without changes must NOT invoke the helper again.
    for attempt in 1..=2 {
        let err = fx.claim().unwrap_err();
        assert!(
            err.contains("pending recovery")
                && err.contains("com.thisisgm.flea.svg")
                && err.contains("occupied")
                && err.contains("shadowed-icons/com.thisisgm.flea.svg")
                && !err.contains("/proc/self/fd"),
            "claim retry #{attempt}: {err}"
        );
        assert_eq!(
            fx.calls(),
            2,
            "unchanged blocked explicit claim retry #{attempt} must not redraw"
        );
        assert_eq!(fs::read_link(&icon_path).unwrap(), foreign_target);
        assert_eq!(fs::read(&foreign_target).unwrap(), foreign_bytes);
        assert_eq!(fs::read(&stash_icon).unwrap(), STATIC_ICON);
        assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    }

    // Once the foreign occupant is removed, explicit claim repairs both slots in one helper call.
    fs::remove_file(fx.root.join("exit-zero-foreign")).unwrap();
    fs::remove_file(&icon_path).unwrap();
    let repaired = fx.claim().unwrap();
    assert!(repaired.contains("synced 2 templates"), "{repaired}");
    assert_eq!(fx.calls(), 3);
    assert!(icon_path.is_symlink() && logo_path.is_symlink());
    assert_eq!(fx.claim().unwrap(), ALREADY_INSTALLED);
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 3);
}

#[test]
fn blocked_recorded_off_retry_skips_redundant_redraw_and_restores_once_clear() {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx.root.script("omarchy-theme-set-icons", RETRY_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    let stash_icon = fx.state().join("shadowed-icons/com.thisisgm.flea.svg");

    fx.claim().unwrap();
    assert_eq!(fx.calls(), 1);
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    // Replace dock link with a live foreign link while leaving logo linked to Omarchy.
    let foreign_bytes = b"<svg><!-- foreign dock link --></svg>\n";
    let foreign_target = fx.root.join("foreign-off.svg");
    fs::write(&foreign_target, foreign_bytes).unwrap();
    fs::remove_file(&icon_path).unwrap();
    symlink(&foreign_target, &icon_path).unwrap();

    // First off removes templates, runs helper once, restores logo, and keeps record for blocked dock.
    let first_off = fx.release().unwrap_err();
    assert!(
        first_off.contains("pending recovery")
            && first_off.contains("kept record")
            && first_off.contains("com.thisisgm.flea.svg")
            && first_off.contains("occupied")
            && first_off.contains("shadowed-icons/com.thisisgm.flea.svg"),
        "first off: {first_off}"
    );
    assert_eq!(fx.calls(), 2);
    assert!(fx.record().is_file());
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert_eq!(fs::read_link(&icon_path).unwrap(), foreign_target);
    assert_eq!(fs::read(&foreign_target).unwrap(), foreign_bytes);
    assert_eq!(fs::read(&stash_icon).unwrap(), STATIC_ICON);

    // 2nd and 3rd off retries must invoke 0 extra helper calls while preserving occupant, backup, and record.
    for attempt in 2..=3 {
        let retry_off = fx.release().unwrap_err();
        assert!(
            retry_off.contains("pending recovery")
                && retry_off.contains("kept record")
                && retry_off.contains("com.thisisgm.flea.svg")
                && retry_off.contains("shadowed-icons/com.thisisgm.flea.svg")
                && !retry_off.contains("cleared record"),
            "off retry #{attempt}: {retry_off}"
        );
        assert_eq!(
            fx.calls(),
            2,
            "unchanged blocked recorded off retry #{attempt} must not redraw"
        );
        assert!(fx.record().is_file());
        assert_eq!(fs::read_link(&icon_path).unwrap(), foreign_target);
        assert_eq!(fs::read(&foreign_target).unwrap(), foreign_bytes);
        assert_eq!(fs::read(&stash_icon).unwrap(), STATIC_ICON);
        assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    }

    // Clearing the foreign dock link lets off restore dock static SVG and remove record with 0 extra helper calls.
    fs::remove_file(&icon_path).unwrap();
    let final_off = fx.release().unwrap();
    assert_eq!(final_off, "icons: restored standalone icons");
    assert_eq!(fx.calls(), 2);
    assert!(!fx.record().exists());
    assert!(!fx.state().join("shadowed-icons").exists());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert_eq!(fx.release().unwrap(), NO_RECORD);
    assert_eq!(fx.calls(), 2);
}
