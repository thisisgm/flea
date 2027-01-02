use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;

const STATIC_ICON: &[u8] = include_bytes!("../packaging/com.thisisgm.flea.svg");
const STATIC_LOGO: &[u8] = include_bytes!("../packaging/com.thisisgm.flea-logo.svg");
const ICON_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea.svg";
const LOGO_REL: &str = "icons/hicolor/scalable/apps/com.thisisgm.flea-logo.svg";

const RECOVERY_HELPER: &str = r#"#!/bin/sh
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

fn write_rel(fx: &Fixture, rel: &str, content: &str) {
    let path = fx.root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, content).unwrap();
}

fn assert_dangling_source_refuses_all_four_paths(
    case_label: &str,
    theme_icons_content: &str,
    source_rel: &str,
    slot_rel: &str,
    other_rel: &str,
) {
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    fx.root.file("icons.name", "papercraft\n");
    write_rel(&fx, "theme/unpacked/icons", theme_icons_content);
    write_rel(&fx, source_rel, "<svg><!-- drawable source --></svg>\n");

    let dangling_path = fx.data().join(slot_rel);
    let other_path = fx.data().join(other_rel);
    fs::remove_file(&dangling_path).unwrap();
    let dangling_target = fx.root.join("missing-foreign.svg");
    symlink(&dangling_target, &dangling_path).unwrap();

    // Sync refuses redraw and preserves dangling foreign symlink untouched.
    let sync_err = fx.sync().unwrap_err();
    assert!(
        sync_err.contains("refused to run") && sync_err.contains("dangling"),
        "{case_label} sync: {sync_err}"
    );
    assert_eq!(fx.calls(), 0, "{case_label} sync calls");
    assert_eq!(fs::read_link(&dangling_path).unwrap(), dangling_target);
    assert!(other_path.is_file() && !other_path.is_symlink());

    // Explicit claim also refuses redraw.
    let claim_err = fx.claim().unwrap_err();
    assert!(
        claim_err.contains("refused to run") && claim_err.contains("dangling"),
        "{case_label} claim: {claim_err}"
    );
    assert_eq!(fx.calls(), 0, "{case_label} claim calls");
    assert_eq!(fs::read_link(&dangling_path).unwrap(), dangling_target);

    // Recorded off refuses redraw and preserves dangling foreign symlink.
    let mut fx_rec = Fixture::new(&["papercraft"]);
    fx_rec.program = fx_rec
        .root
        .script("omarchy-theme-set-icons", RECOVERY_HELPER);
    seed_standalone(&fx_rec, STATIC_ICON, STATIC_LOGO);
    fx_rec.claim().unwrap();
    assert_eq!(fx_rec.calls(), 1);
    fx_rec.root.file("icons.name", "papercraft\n");
    write_rel(&fx_rec, "theme/unpacked/icons", theme_icons_content);
    write_rel(&fx_rec, source_rel, "<svg><!-- custom --></svg>\n");
    let rec_dangling = fx_rec.data().join(slot_rel);
    let rec_target = fx_rec.root.join("missing-rec.svg");
    fs::remove_file(&rec_dangling).unwrap();
    symlink(&rec_target, &rec_dangling).unwrap();
    let off_rec = fx_rec.release().unwrap_err();
    assert!(
        off_rec.contains("refused to run") && off_rec.contains("dangling"),
        "{case_label} recorded off: {off_rec}"
    );
    assert_eq!(fx_rec.calls(), 1, "{case_label} recorded off calls");
    assert_eq!(fs::read_link(&rec_dangling).unwrap(), rec_target);
    assert!(fx_rec.record().is_file());

    // Unrecorded off (no default-icons.txt, stashed icon + Omarchy symlink on other slot) refuses too.
    fs::remove_file(fx_rec.record()).unwrap();
    let off_unrec = fx_rec.release().unwrap_err();
    assert!(
        off_unrec.contains("refused to run") && off_unrec.contains("dangling"),
        "{case_label} unrecorded off: {off_unrec}"
    );
    assert_eq!(fx_rec.calls(), 1, "{case_label} unrecorded off calls");
    assert_eq!(fs::read_link(&rec_dangling).unwrap(), rec_target);
}

#[test]
fn normalized_mixed_case_spaced_theme_set_blocks_dangling_foreign_redraw_in_both_slots() {
    for (slot_label, slot_rel, other_rel, source_file) in [
        (
            "dock-plain-svg",
            ICON_REL,
            LOGO_REL,
            "com.thisisgm.flea.svg",
        ),
        (
            "dock-template",
            ICON_REL,
            LOGO_REL,
            "com.thisisgm.flea.svg.tpl",
        ),
        (
            "logo-plain-svg",
            LOGO_REL,
            ICON_REL,
            "com.thisisgm.flea-logo.svg",
        ),
        (
            "logo-template",
            LOGO_REL,
            ICON_REL,
            "com.thisisgm.flea-logo.svg.tpl",
        ),
    ] {
        assert_dangling_source_refuses_all_four_paths(
            slot_label,
            " My Set \n",
            &format!("home/.config/omarchy/icons/my-set/{source_file}"),
            slot_rel,
            other_rel,
        );
    }

    // Unreadable/unsafe theme/unpacked/icons also declines redraw when a dangling foreign symlink is present.
    for (label, broken_link) in [("unsafe-name", false), ("broken-theme-link", true)] {
        let mut fx = Fixture::new(&["papercraft"]);
        fx.program = fx.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
        seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
        if broken_link {
            symlink(fx.root.join("missing-theme-dir"), fx.root.join("theme")).unwrap();
        } else {
            write_rel(&fx, "theme/unpacked/icons", "../evil\n");
        }
        let icon_path = fx.data().join(ICON_REL);
        fs::remove_file(&icon_path).unwrap();
        let dangling_target = fx.root.join("missing-user.svg");
        symlink(&dangling_target, &icon_path).unwrap();
        let err = fx.sync().unwrap_err();
        assert!(
            err.contains("refused to run") && err.contains("dangling"),
            "{label}: {err}"
        );
        assert_eq!(fx.calls(), 0, "{label}");
        assert_eq!(fs::read_link(&icon_path).unwrap(), dangling_target);
    }
}

#[test]
fn original_and_empty_theme_icon_sets_guard_dangling_foreign_links_across_all_paths() {
    for (label, theme_val, source_rel, slot_rel, other_rel) in [
        (
            "original-user-dock-svg",
            "original\n",
            "home/.config/omarchy/icons/original/com.thisisgm.flea.svg",
            ICON_REL,
            LOGO_REL,
        ),
        (
            "original-user-dock-tpl",
            " Original \n",
            "home/.config/omarchy/icons/original/com.thisisgm.flea.svg.tpl",
            ICON_REL,
            LOGO_REL,
        ),
        (
            "original-user-logo-svg",
            "original\n",
            "home/.config/omarchy/icons/original/com.thisisgm.flea-logo.svg",
            LOGO_REL,
            ICON_REL,
        ),
        (
            "original-system-logo-svg",
            "original\n",
            "system/icons/original/com.thisisgm.flea-logo.svg",
            LOGO_REL,
            ICON_REL,
        ),
        (
            "empty-theme-user-dock-svg",
            "",
            "home/.config/omarchy/icons/com.thisisgm.flea.svg",
            ICON_REL,
            LOGO_REL,
        ),
        (
            "whitespace-theme-user-logo-svg",
            "   \n\t ",
            "home/.config/omarchy/icons/com.thisisgm.flea-logo.svg",
            LOGO_REL,
            ICON_REL,
        ),
        (
            "empty-theme-system-dock-tpl",
            "\n",
            "system/icons/com.thisisgm.flea.svg.tpl",
            ICON_REL,
            LOGO_REL,
        ),
    ] {
        assert_dangling_source_refuses_all_four_paths(
            label, theme_val, source_rel, slot_rel, other_rel,
        );
    }
}

#[test]
fn sync_reconciles_previously_stashed_missing_slot_and_propagates_blocked_on_all_sets() {
    // 1. Exact Astra scenario: claim both -> drop both links -> restore STATIC_LOGO only ->
    // helper plants foreign-icon.svg on dock and exits 0 -> sync must report actionable blocked error.
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    let stash_icon = fx.state().join("shadowed-icons/com.thisisgm.flea.svg");

    fx.claim().unwrap();
    assert_eq!(fx.calls(), 1);
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    fs::remove_file(&icon_path).unwrap();
    fs::remove_file(&logo_path).unwrap();
    fs::write(&logo_path, STATIC_LOGO).unwrap();
    let foreign_bytes = b"<svg><!-- foreign dock occupant --></svg>\n";
    let foreign_target = fx.root.join("foreign-icon.svg");
    fs::write(&foreign_target, foreign_bytes).unwrap();
    fx.root.file("exit-zero-foreign", "");

    let err1 = fx.sync().unwrap_err();
    assert!(
        err1.contains("pending recovery")
            && err1.contains("com.thisisgm.flea.svg")
            && err1.contains("occupied")
            && err1.contains("shadowed-icons/com.thisisgm.flea.svg")
            && !err1.contains("/proc/self/fd"),
        "first sync: {err1}"
    );
    assert_eq!(fx.calls(), 2);
    assert_eq!(fs::read_link(&icon_path).unwrap(), foreign_target);
    assert_eq!(fs::read(&foreign_target).unwrap(), foreign_bytes);
    assert_eq!(fs::read(&stash_icon).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);

    // Next sync surfaces pending recovery WITHOUT forcing a futile helper redraw (0 new helper calls!).
    let err2 = fx.sync().unwrap_err();
    assert!(
        err2.contains("pending recovery")
            && err2.contains("com.thisisgm.flea.svg")
            && err2.contains("shadowed-icons/com.thisisgm.flea.svg")
            && !err2.contains("/proc/self/fd"),
        "retry sync: {err2}"
    );
    assert_eq!(
        fx.calls(),
        2,
        "retry sync must not invoke helper while occupied"
    );
    assert_eq!(fs::read_link(&icon_path).unwrap(), foreign_target);
    assert_eq!(fs::read(&foreign_target).unwrap(), foreign_bytes);
    assert_eq!(fs::read(&stash_icon).unwrap(), STATIC_ICON);

    // Once foreign occupant is removed, next sync restores verified static dock SVG and clears backup cleanly.
    fs::remove_file(&icon_path).unwrap();
    let ok = fx.sync().unwrap();
    assert!(ok.contains("restored standalone icons"), "{ok}");
    assert_eq!(
        fx.calls(),
        2,
        "restore after clearing occupant needs 0 helper calls"
    );
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert!(!fx.state().join("shadowed-icons").exists());
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 2);

    // 2. Non-built-in / original / custom sets propagate blocked results on both sync and claim.
    for other_set in ["original", "my-custom-set"] {
        let mut fx2 = Fixture::new(&["papercraft"]);
        fx2.program = fx2.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
        seed_standalone(&fx2, STATIC_ICON, STATIC_LOGO);
        let icon2 = fx2.data().join(ICON_REL);
        let logo2 = fx2.data().join(LOGO_REL);
        let stash2 = fx2.state().join("shadowed-icons/com.thisisgm.flea.svg");

        fx2.claim().unwrap();
        let calls_after_claim = fx2.calls();
        fs::remove_file(&icon2).unwrap();
        fs::remove_file(&logo2).unwrap();
        let foreign2 = fx2.root.join("foreign2.svg");
        fs::write(&foreign2, foreign_bytes).unwrap();
        symlink(&foreign2, &icon2).unwrap();
        fx2.root.file("icons.name", &format!("{other_set}\n"));

        let s_err = fx2.sync().unwrap_err();
        assert!(
            s_err.contains("pending recovery")
                && s_err.contains("com.thisisgm.flea.svg")
                && s_err.contains("shadowed-icons/com.thisisgm.flea.svg"),
            "{other_set} sync: {s_err}"
        );
        assert_eq!(fx2.calls(), calls_after_claim);
        assert_eq!(fs::read(&logo2).unwrap(), STATIC_LOGO);
        assert_eq!(fs::read(&stash2).unwrap(), STATIC_ICON);

        let c_err = fx2.claim().unwrap_err();
        assert!(
            c_err.contains("pending recovery")
                && c_err.contains("com.thisisgm.flea.svg")
                && c_err.contains("shadowed-icons/com.thisisgm.flea.svg"),
            "{other_set} claim: {c_err}"
        );
        assert_eq!(fs::read_link(&icon2).unwrap(), foreign2);
        assert_eq!(fs::read(&stash2).unwrap(), STATIC_ICON);

        // Clearing the foreign occupant lets sync restore the static dock icon and finish cleanly.
        fs::remove_file(&icon2).unwrap();
        assert_eq!(fx2.sync().unwrap(), OTHER_SET, "{other_set} final sync");
        assert_eq!(fs::read(&icon2).unwrap(), STATIC_ICON);
        assert!(!fx2.state().join("shadowed-icons").exists());
    }
}
