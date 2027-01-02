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
if [ -e "$root/draw-none" ]; then
  exit 0
fi
if [ -e "$root/keep-links" ]; then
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

#[test]
fn dangling_foreign_hicolor_link_with_drawable_source_blocks_global_redraw() {
    for (label, source_rel) in [
        (
            "user-template",
            "home/.config/omarchy/icons/papercraft/com.thisisgm.flea.svg.tpl",
        ),
        (
            "user-plain-svg",
            "home/.config/omarchy/icons/papercraft/com.thisisgm.flea.svg",
        ),
        (
            "upstream-template",
            "system/icons/papercraft/com.thisisgm.flea.svg.tpl",
        ),
    ] {
        let mut fx = Fixture::new(&["papercraft"]);
        fx.program = fx.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
        seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
        let icon_path = fx.data().join(ICON_REL);
        let logo_path = fx.data().join(LOGO_REL);
        fs::remove_file(&icon_path).unwrap();
        let dangling_target = fx.root.join("nonexistent-custom.svg");
        symlink(&dangling_target, &icon_path).unwrap();
        write_rel(&fx, source_rel, "<svg><!-- drawable --></svg>\n");

        // Sync and explicit claim must refuse global redraw so the dangling link is never clobbered.
        let sync_err = fx.sync().unwrap_err();
        assert!(
            sync_err.contains("refused to run") && sync_err.contains("dangling"),
            "{label}: {sync_err}"
        );
        assert_eq!(fx.calls(), 0, "{label}");
        assert_eq!(
            fs::read_link(&icon_path).unwrap(),
            dangling_target,
            "{label}"
        );
        assert!(logo_path.is_file() && !logo_path.is_symlink(), "{label}");
        assert!(
            !fx.user().join("papercraft").join(LOGO_FILE).exists(),
            "{label}"
        );

        let claim_err = fx.claim().unwrap_err();
        assert!(claim_err.contains("refused to run"), "{label}: {claim_err}");
        assert_eq!(fx.calls(), 0, "{label}");
        assert_eq!(
            fs::read_link(&icon_path).unwrap(),
            dangling_target,
            "{label}"
        );
    }

    // Off also refuses global redraw when a dangling foreign link has a drawable user source.
    let mut fx_off = Fixture::new(&["papercraft"]);
    fx_off.program = fx_off
        .root
        .script("omarchy-theme-set-icons", RECOVERY_HELPER);
    seed_standalone(&fx_off, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx_off.data().join(ICON_REL);
    let logo_path = fx_off.data().join(LOGO_REL);
    fx_off.claim().unwrap();
    assert_eq!(fx_off.calls(), 1);

    // Replace icon slot with dangling foreign link and customize its template so off won't remove it.
    fs::remove_file(&icon_path).unwrap();
    let dangling_target = fx_off.root.join("missing-target.svg");
    symlink(&dangling_target, &icon_path).unwrap();
    fs::write(
        fx_off.user().join("papercraft").join(ICON_FILE),
        "<svg><!-- custom --></svg>\n",
    )
    .unwrap();
    let off_err = fx_off.release().unwrap_err();
    assert!(
        off_err.contains("refused to run") && off_err.contains("dangling"),
        "{off_err}"
    );
    assert_eq!(
        fx_off.calls(),
        1,
        "off must not invoke helper over dangling foreign link"
    );
    assert_eq!(fs::read_link(&icon_path).unwrap(), dangling_target);
    assert!(fx_off.record().is_file());
    assert!(fx_off.user().join("papercraft").join(LOGO_FILE).is_file());

    // Once the dangling foreign link and custom template are cleared, off completes cleanly and restores both static icons.
    fs::remove_file(&icon_path).unwrap();
    fs::remove_file(fx_off.user().join("papercraft").join(ICON_FILE)).unwrap();
    fx_off.release().unwrap();
    assert!(!fx_off.record().exists());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
}

#[test]
fn later_theme_redraw_dropping_both_or_one_link_restores_static_and_recovers() {
    // (a) Both links active -> theme switches to original (icons.name stays papercraft) and drops both links.
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    fx.root.file("icons.name", "papercraft\n");
    fx.root.file("icons.revision", "rev-1\n");
    fx.claim().unwrap();
    assert_eq!(fx.calls(), 1);
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    // Theme switches theme/unpacked/icons to original, removes both links, advances revision.
    write_rel(&fx, "theme/unpacked/icons", "original\n");
    fx.root.file("icons.revision", "rev-2\n");
    fx.root.file("draw-none", "");
    fs::remove_file(&icon_path).unwrap();
    fs::remove_file(&logo_path).unwrap();

    // Sync reconciles missing stashed icons directly without looping helper calls.
    let line = fx.sync().unwrap();
    assert!(line.contains("restored standalone icons"), "{line}");
    assert_eq!(fx.calls(), 1, "sync should not invoke futile helper redraw");
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert!(!fx.state().join("shadowed-icons").exists());
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 1);

    // Later drawable revision restores themed symlinks cleanly.
    fs::remove_file(fx.root.join("draw-none")).unwrap();
    write_rel(&fx, "theme/unpacked/icons", "papercraft\n");
    fx.root.file("icons.revision", "rev-3\n");
    assert!(fx.sync().unwrap().contains("synced 2 templates"));
    assert_eq!(fx.calls(), 2);
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    // (b) Explicit claim after both links vanish on an undrawable revision also restores static fallbacks.
    fx.root.file("icons.revision", "rev-4\n");
    fx.root.file("draw-none", "");
    fs::remove_file(&icon_path).unwrap();
    fs::remove_file(&logo_path).unwrap();
    assert!(fx.claim().unwrap().contains("restored standalone icons"));
    assert_eq!(fx.calls(), 3);
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 3);

    // (c) Dropping ONLY the logo link after user deletes recorded logo template restores only logo fallback.
    fs::remove_file(fx.root.join("draw-none")).unwrap();
    fx.root.file("icons.revision", "rev-5\n");
    fx.sync().unwrap();
    assert!(icon_path.is_symlink() && logo_path.is_symlink());
    let calls_before_drop = fx.calls();
    fs::remove_file(fx.user().join("papercraft").join(LOGO_FILE)).unwrap();
    fs::remove_file(&logo_path).unwrap();
    fx.root.file("icons.revision", "rev-6\n");
    fx.sync().unwrap();
    assert_eq!(fx.calls(), calls_before_drop);
    assert!(icon_path.is_symlink(), "dock icon symlink must stay active");
    assert!(logo_path.is_file() && !logo_path.is_symlink());
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), calls_before_drop);

    // Explicit claim reinstalls logo template and re-links logo.
    fx.claim().unwrap();
    assert!(icon_path.is_symlink() && logo_path.is_symlink());
}

#[test]
fn non_object_json_manifest_preserves_backups_and_record_until_repaired() {
    for bad_json in ["[]", "null", "\"str\"", "42"] {
        let mut fx = Fixture::new(&["papercraft"]);
        fx.program = fx.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
        seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
        let icon_path = fx.data().join(ICON_REL);
        let logo_path = fx.data().join(LOGO_REL);
        let manifest_path = fx.data().join("flea/desktop-files.json");
        let valid_manifest = fs::read_to_string(&manifest_path).unwrap();

        fx.claim().unwrap();
        assert!(icon_path.is_symlink() && logo_path.is_symlink());

        // Corrupt manifest with valid non-object JSON and drop both links.
        fs::write(&manifest_path, bad_json).unwrap();
        fs::remove_file(&icon_path).unwrap();
        fs::remove_file(&logo_path).unwrap();

        // Sync on original and on papercraft, plus off, must preserve both backups and default-icons.txt.
        let stash_icon = fx.state().join("shadowed-icons/com.thisisgm.flea.svg");
        let stash_logo = fx.state().join("shadowed-icons/com.thisisgm.flea-logo.svg");
        fx.root.file("icons.name", "original\n");
        let orig_err = fx.sync().unwrap_err();
        assert!(
            orig_err.contains("pending recovery")
                && orig_err.contains("unreadable")
                && orig_err.contains("shadowed-icons"),
            "{bad_json}: {orig_err}"
        );
        assert!(stash_icon.is_file() && stash_logo.is_file(), "{bad_json}");
        assert!(fx.record().is_file(), "{bad_json}");

        fx.root.file("icons.name", "papercraft\n");
        let sync_err = fx.sync().unwrap_err();
        assert!(
            sync_err.contains("unreadable") && sync_err.contains("shadowed-icons"),
            "{bad_json}: {sync_err}"
        );
        assert!(stash_icon.is_file() && stash_logo.is_file(), "{bad_json}");

        let off_err = fx.release().unwrap_err();
        assert!(
            off_err.contains("pending recovery") && off_err.contains("shadowed-icons"),
            "{bad_json}: {off_err}"
        );
        assert!(!off_err.contains("cleared record"), "{bad_json}: {off_err}");
        assert!(fx.record().is_file(), "{bad_json}");
        assert!(stash_icon.is_file() && stash_logo.is_file(), "{bad_json}");

        // Repairing manifest allows retry off to restore both static SVGs cleanly.
        fs::write(&manifest_path, &valid_manifest).unwrap();
        fx.release().unwrap();
        assert!(!fx.record().exists(), "{bad_json}");
        assert!(!fx.state().join("shadowed-icons").exists(), "{bad_json}");
        assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON, "{bad_json}");
        assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO, "{bad_json}");
    }
}

#[test]
fn exit_zero_foreign_occupant_and_pending_off_report_actionable_recovery() {
    // (a) Helper exits 0 after planting a foreign symlink on a cleared slot.
    let mut fx = Fixture::new(&["papercraft"]);
    fx.program = fx.root.script("omarchy-theme-set-icons", RECOVERY_HELPER);
    seed_standalone(&fx, STATIC_ICON, STATIC_LOGO);
    let icon_path = fx.data().join(ICON_REL);
    let logo_path = fx.data().join(LOGO_REL);
    fx.root.file("foreign-icon.svg", "<svg/>");
    fx.root.file("exit-zero-foreign", "");

    let err = fx.claim().unwrap_err();
    assert!(
        err.contains("com.thisisgm.flea.svg")
            && err.contains("occupied")
            && err.contains("shadowed-icons/com.thisisgm.flea.svg")
            && !err.contains("/proc/self/fd"),
        "{err}"
    );
    assert_eq!(
        fs::read_link(&icon_path).unwrap(),
        fx.root.join("foreign-icon.svg")
    );
    let stashed_icon = fx.state().join("shadowed-icons/com.thisisgm.flea.svg");
    assert_eq!(fs::read(&stashed_icon).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);

    // Clearing the foreign occupant and retrying claim succeeds and links both icons.
    fs::remove_file(fx.root.join("exit-zero-foreign")).unwrap();
    fs::remove_file(&icon_path).unwrap();
    fx.claim().unwrap();
    assert!(icon_path.is_symlink() && logo_path.is_symlink());

    // (b) Repeated off with templates absent and a lingering Omarchy link reports pending recovery, never "cleared record".
    fx.root.file("keep-links", "");
    let first_off = fx.release().unwrap_err();
    assert!(
        first_off.contains("pending recovery")
            && first_off.contains("still links to Omarchy")
            && first_off.contains("shadowed-icons")
            && !first_off.contains("cleared record"),
        "{first_off}"
    );
    assert!(fx.record().is_file());
    // Templates are now absent; repeat off still reports pending recovery (never "cleared record").
    let second_off = fx.release().unwrap_err();
    assert!(
        second_off.contains("pending recovery")
            && second_off.contains("kept record")
            && !second_off.contains("cleared record"),
        "{second_off}"
    );
    assert!(fx.record().is_file());

    // Also verify missing-helper repeat off when templates are already absent never says "cleared record".
    let saved_helper = fx.program.clone();
    fx.program = fx.root.join("missing-helper");
    let no_helper_off = fx.release().unwrap();
    assert!(
        no_helper_off.contains("pending icon restore")
            && no_helper_off.contains("kept record")
            && no_helper_off.contains("shadowed-icons")
            && no_helper_off.contains("not installed")
            && !no_helper_off.contains("cleared record"),
        "{no_helper_off}"
    );
    assert!(fx.record().is_file());

    // Once helper clears links (or occupant is removed), retry off restores both SVGs and clears record.
    fx.program = saved_helper;
    fs::remove_file(fx.root.join("keep-links")).unwrap();
    fx.release().unwrap();
    assert!(!fx.record().exists());
    assert!(!fx.state().join("shadowed-icons").exists());
    assert_eq!(fs::read(&icon_path).unwrap(), STATIC_ICON);
    assert_eq!(fs::read(&logo_path).unwrap(), STATIC_LOGO);
}
