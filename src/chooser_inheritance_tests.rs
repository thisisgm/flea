use super::*;

#[test]
fn a_new_override_preserves_lower_priority_interfaces_and_yields_to_future_vendor_changes() {
    let dir = TestDir::new("chooser-inheritance");
    let vendor = dir.dir("vendor");
    let location = vendor.join("xdg-desktop-portal");
    fs::create_dir(&location).unwrap();
    let template = location.join("gnome-portals.conf");
    fs::write(&template, NAUTILUS).unwrap();
    let base = inherited::find("ubuntu:GNOME", [vendor]).unwrap();
    assert_eq!(base, template);
    let path = dir.join("ubuntu-portals.conf");
    claim_chooser(
        (path.clone(), true, Some(base.clone())),
        preferred_for("ubuntu:GNOME"),
    )
    .unwrap();
    let claimed = fs::read_to_string(&path).unwrap();
    assert!(claimed.contains("default=hyprland;gtk\n"));
    assert!(claimed.contains("FileChooser=flea;gnome;gtk\n"));
    let vendor_update = "[preferred]\ndefault=gnome;gtk\n";
    fs::write(&template, vendor_update).unwrap();
    release_chooser(dir.path()).unwrap();
    assert!(!path.exists());
    claim_chooser(
        (path.clone(), true, Some(base)),
        preferred_for("ubuntu:GNOME"),
    )
    .unwrap();
    let claimed_again = fs::read_to_string(&path).unwrap();
    assert!(claimed_again.contains("default=gnome;gtk\n"));
    let own = "org.freedesktop.impl.portal.Secret=gnome-keyring\n";
    let edited = format!("{claimed_again}{own}");
    fs::write(&path, edited).unwrap();
    release_chooser(dir.path()).unwrap();
    let preserved = fs::read_to_string(path).unwrap();
    assert!(preserved.contains(own));
    assert!(!preserved.contains("FileChooser="));
}

#[test]
fn effective_conf_prefers_user_files_and_derives_the_new_override_name() {
    let dir = TestDir::new("chooser-effective");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=gnome\n");
    let find = |desktops| {
        inherited::effective_conf(dir.path(), "flea --picker", desktops, |_| {
            Some(vendor.clone())
        })
        .unwrap()
    };
    let plain = dir.join("portals.conf");
    let desktop = dir.join("ubuntu-portals.conf");
    assert_eq!(
        find("ubuntu:GNOME"),
        (desktop.clone(), true, Some(vendor.clone()))
    );
    assert_eq!(find("../bad"), (plain.clone(), false, Some(vendor.clone())));

    fs::write(&plain, "[preferred]\ndefault=custom\n").unwrap();
    let target = find("ubuntu:GNOME");
    assert_eq!(target.0, plain);
    claim_chooser(target, "flea;gnome;gtk").unwrap();
    assert_eq!(
        fs::read_to_string(&plain).unwrap(),
        format!("{GROUP}\ndefault=custom\n{IFACE}=flea;gnome;gtk\n")
    );
    assert!(!desktop.exists());

    fs::write(&desktop, "[preferred]\ndefault=gtk\n").unwrap();
    assert_eq!(find("ubuntu:GNOME"), (desktop, true, None));
}

#[test]
fn the_vendor_resolver_checks_config_etc_data_home_and_data_dirs_in_order() {
    let dir = TestDir::new("chooser-root-order");
    let roots = ["config", "etc", "data-home", "data", "share"].map(|name| dir.dir(name));
    let files = roots.each_ref().map(|root| {
        let portal = root.join("xdg-desktop-portal");
        fs::create_dir(&portal).unwrap();
        let file = portal.join("gnome-portals.conf");
        fs::write(&file, NAUTILUS).unwrap();
        file
    });
    let resolve = || {
        inherited::resolve_in(
            "ubuntu:GNOME",
            roots[0].as_os_str(),
            Some(roots[2].clone()),
            roots[3].as_os_str(),
            &roots[1],
            &roots[4],
        )
    };
    for file in files {
        assert_eq!(resolve().as_ref(), Some(&file));
        dir.assert_contains(&file);
        fs::remove_file(file).unwrap();
    }
    assert_eq!(resolve(), None);
}

#[test]
fn reclaim_upgrades_a_legacy_plain_override_to_vendor_routing() {
    let dir = TestDir::new("chooser-legacy-inheritance");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=kde\n");
    let path = dir.file("portals.conf", &format!("{GROUP}\n{IFACE}={PREFERRED}\n"));
    let target =
        inherited::effective_conf(dir.path(), "flea --picker", "KDE", |_| Some(vendor)).unwrap();
    assert_eq!(target.0, path);
    claim_chooser(target, preferred_for("KDE")).unwrap();
    let upgraded = fs::read_to_string(&path).unwrap();
    assert!(upgraded.contains("default=kde\n"));
    assert!(upgraded.contains("FileChooser=flea;kde;gtk\n"));
    release_chooser(dir.path()).unwrap();
    assert!(!path.exists());
}

#[test]
fn reclaim_keeps_user_edits_in_a_legacy_plain_override() {
    let dir = TestDir::new("chooser-legacy-edit");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=kde\n");
    let text = format!("{GROUP}\n{IFACE}={PREFERRED}\nSecret=gnome-keyring\n");
    let path = dir.file("portals.conf", &text);
    let target =
        inherited::effective_conf(dir.path(), "flea --picker", "GNOME", |_| Some(vendor)).unwrap();
    assert!(target.2.is_some());
    claim_chooser(target, PREFERRED).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), text);
}

#[test]
fn reclaim_keeps_a_symlink_to_a_legacy_plain_override() {
    let dir = TestDir::new("chooser-legacy-symlink");
    let vendor = dir.file("vendor.conf", "[preferred]\ndefault=kde\n");
    let text = format!("{GROUP}\n{IFACE}={PREFERRED}\n");
    let managed = dir.file("managed.conf", &text);
    let path = dir.join("portals.conf");
    std::os::unix::fs::symlink(&managed, &path).unwrap();
    let target =
        inherited::effective_conf(dir.path(), "flea --picker", "GNOME", |_| Some(vendor)).unwrap();
    assert!(target.2.is_some());
    claim_chooser(target, PREFERRED).unwrap();
    assert_eq!(path.read_link().unwrap(), managed);
    assert_eq!(fs::read_to_string(path).unwrap(), text);
}
