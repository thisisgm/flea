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
        inherited::effective_conf(dir.path(), "flea --picker", desktops, None, |_, _| {
            Ok(Some(vendor.clone()))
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
    let target = inherited::effective_conf(dir.path(), "flea --picker", "KDE", None, |_, _| {
        Ok(Some(vendor))
    })
    .unwrap();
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
    let target = inherited::effective_conf(dir.path(), "flea --picker", "GNOME", None, |_, _| {
        Ok(Some(vendor))
    })
    .unwrap();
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
    let target = inherited::effective_conf(dir.path(), "flea --picker", "GNOME", None, |_, _| {
        Ok(Some(vendor))
    })
    .unwrap();
    assert!(target.2.is_some());
    claim_chooser(target, PREFERRED).unwrap();
    assert_eq!(path.read_link().unwrap(), managed);
    assert_eq!(fs::read_to_string(path).unwrap(), text);
}

fn padded_portal(total_bytes: usize) -> String {
    let head = format!("{GROUP}\n{IFACE}=folio;gtk\n#");
    let pad = total_bytes.checked_sub(head.len() + 1).expect("total > head");
    format!("{head}{}\n", "x".repeat(pad))
}

#[test]
fn portal_prewrite_1_mib_guard_roundtrips_exact_fit_and_refuses_one_byte_over() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TestDir::new("chooser-1mib-guard");
    let exact_in = padded_portal(1_048_510);
    let over_in = padded_portal(1_048_511);
    assert_eq!(exact_in.len(), 1_048_510);
    assert_eq!(over_in.len(), 1_048_511);

    for (name, desktop_file) in [("portals.conf", false), ("test-portals.conf", true)] {
        let path = dir.join(name);
        fs::write(&path, &exact_in).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        claim_chooser((path.clone(), desktop_file, None), PREFERRED).expect("exact fit claims");
        assert_eq!(fs::metadata(&path).unwrap().len(), PORTAL_CONF_MAX);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        release_chooser(dir.path()).expect("exact fit releases");
        assert_eq!(fs::read_to_string(&path).unwrap(), exact_in);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);

        fs::write(&path, &over_in).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let err = claim_chooser((path.clone(), desktop_file, None), PREFERRED)
            .expect_err("one byte over must refuse");
        assert!(err.contains("1 MiB") && err.contains("1048576"), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), over_in);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_file(&path).unwrap();
    }
}

#[test]
fn drop_preferred_restores_saved_route_once_on_duplicate_flea_keys() {
    let saved = "r".repeat(200_000);
    let mut text = format!("{GROUP}\n# flea replaced: {IFACE}={saved}\n");
    for _ in 0..10 {
        text.push_str(&format!("{IFACE}={PREFERRED}\n"));
    }
    let out = drop_preferred(&text, IFACE).expect("drop");
    assert_eq!(out.matches(&saved).count(), 1);
    assert!(out.len() < text.len());
    assert_eq!(out, format!("{GROUP}\n{IFACE}={saved}\n"));
}

#[test]
fn chooser_inherited_lookup_fails_closed_on_deadline_expiry() {
    use std::time::{Duration, Instant};
    let dir = TestDir::new("chooser-deadline");
    let expired = Some(Instant::now());
    let err = inherited::effective_conf(dir.path(), "flea --picker", "Test", expired, |_, _| {
        panic!("must not call resolve after expiry")
    })
    .unwrap_err();
    assert!(err.contains("timed out"), "{err}");

    let desktops: String = (0..2000).map(|i| format!("d{i:04}")).collect::<Vec<_>>().join(":");
    let roots: Vec<PathBuf> = (0..1000).map(|i| PathBuf::from(format!("/no/r{i:04}"))).collect();
    let started = Instant::now();
    let err = inherited::find_before(&desktops, roots, Some(started + Duration::from_millis(2)))
        .unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());

    let routing = release_chooser_before(dir.path(), Some(Instant::now()));
    assert!(routing.report.is_none());
    let err = routing.error.expect("timed out");
    assert!(err.contains("timed out"), "{err}");
}

#[test]
fn padded_vendor_root_does_not_suppress_short_spelling_for_portal_lookup() {
    let dir = TestDir::new("chooser-padded-root");
    let user = dir.dir("user");
    let vendor = dir.dir("vendor");
    let fallback = dir.dir("fallback");
    let empty = dir.dir("empty");
    let vendor_portal = vendor.join("xdg-desktop-portal");
    let fallback_portal = fallback.join("xdg-desktop-portal");
    fs::create_dir(&vendor_portal).unwrap();
    fs::create_dir(&fallback_portal).unwrap();
    let vendor_file = vendor_portal.join("test-portals.conf");
    let fallback_file = fallback_portal.join("test-portals.conf");
    fs::write(
        &vendor_file,
        "[preferred]\ndefault=vendor_high\norg.freedesktop.impl.portal.Secret=vendor_secret\n",
    )
    .unwrap();
    fs::write(
        &fallback_file,
        "[preferred]\ndefault=fallback_low\norg.freedesktop.impl.portal.Secret=fallback_secret\n",
    )
    .unwrap();

    let base = dir.path().to_str().unwrap();
    let slashes = 4064usize
        .checked_sub(base.len() + "vendor".len())
        .expect("4064 > base + vendor");
    let padded = PathBuf::from(format!("{base}{}vendor", "/".repeat(slashes)));
    assert_eq!(padded.as_os_str().len(), 4064);
    let padded_dir = padded.join("xdg-desktop-portal");
    assert_eq!(padded_dir.join("test-portals.conf").as_os_str().len(), 4101);
    assert_eq!(padded_dir.join("portals.conf").as_os_str().len(), 4096);
    assert!(!padded_dir.join("test-portals.conf").is_file());
    assert!(!padded_dir.join("portals.conf").is_file());

    let found_three = inherited::find_before(
        "Test:TEST:test",
        [padded.clone(), vendor.clone(), fallback.clone()],
        None,
    )
    .unwrap();
    assert_eq!(found_three.as_ref(), Some(&vendor_file));

    let found_two = inherited::find_before("Test", [padded.clone(), vendor.clone()], None).unwrap();
    assert_eq!(found_two.as_ref(), Some(&vendor_file));

    let found_dup =
        inherited::find_before("Test", [empty.clone(), empty, vendor.clone()], None).unwrap();
    assert_eq!(found_dup.as_ref(), Some(&vendor_file));

    let target = inherited::effective_conf(&user, "flea --picker", "Test", None, |desktops, dl| {
        inherited::find_before(desktops, [padded, vendor, fallback], dl)
    })
    .unwrap();
    assert_eq!(target, (user.join("test-portals.conf"), true, Some(vendor_file)));
    claim_chooser(target, PREFERRED).unwrap();
    let claimed = fs::read_to_string(user.join("test-portals.conf")).unwrap();
    assert!(claimed.contains("default=vendor_high\n"), "{claimed}");
    assert!(claimed.contains("Secret=vendor_secret\n"), "{claimed}");
    assert!(claimed.contains("FileChooser=flea;gtk\n"), "{claimed}");
    assert!(!claimed.contains("fallback_low"), "{claimed}");
    assert!(!claimed.contains("fallback_secret"), "{claimed}");
    release_chooser(&user).unwrap();
    assert!(!user.join("test-portals.conf").exists());
}

#[test]
fn release_both_reserves_partial_portal_stdout_across_oversized_defaults_and_skips_zero_change() {
    use crate::claims::{release_both_with_steps, StreamBudget, STDOUT_CAP};
    let dir = TestDir::new("chooser-release-both-reserve");
    let first = dir.file("a-portals.conf", CLAIMED_FOLIO);
    let second = dir.file("b-portals.conf", CLAIMED_FOLIO);
    let mut budget = StreamBudget::buffered();
    let status = release_both_with_steps(
        true,
        &mut budget,
        |routing_dl| {
            let mut ticks = 0usize;
            release_chooser_with(dir.path(), Some(routing_dl), || {
                ticks += 1;
                if ticks == 1 { routing_dl - Duration::from_secs(1) } else { routing_dl }
            })
        },
        |_, _, budget| {
            budget.println(&format!("udiskie: {}", "d".repeat(17_000)));
            0
        },
        |routing, op_dl, budget| {
            report_with(routing, Ok("window: skipped".into()), op_dl, budget, false)
        },
    );
    let (stdout, stderr) = budget.take_captured();
    assert_eq!(status, 1);
    assert_eq!(fs::read_to_string(&first).unwrap(), FOLIO_OMARCHY);
    assert_eq!(fs::read_to_string(&second).unwrap(), CLAIMED_FOLIO);
    assert!(stdout.len() <= STDOUT_CAP, "len={}", stdout.len());
    let defaults_pos = stdout.find("udiskie: dddd").expect("defaults line");
    let report_pos = stdout.find("folio;gtk put back in").expect("partial portal report");
    let file_pos = stdout.find("a-portals.conf").expect("restored portal filename");
    let restart_pos = stdout
        .find("xdg-desktop-portal reads this at startup")
        .expect("portal restart guidance");
    assert!(defaults_pos < report_pos && report_pos < file_pos && file_pos < restart_pos, "{stdout}");
    assert!(stdout.contains(AT_STARTUP) || stdout.contains(SESSION_RESTART), "{stdout}");
    assert!(stderr.contains("flea: portal configuration cleanup timed out"), "{stderr}");

    let mut zero_budget = StreamBudget::buffered();
    let zero_status = release_both_with_steps(
        true,
        &mut zero_budget,
        |routing_dl| release_chooser_with(dir.path(), Some(routing_dl), || routing_dl),
        |_, _, budget| {
            budget.println("udiskie: nothing to undo");
            0
        },
        |routing, op_dl, budget| {
            report_with(routing, Ok("window: skipped".into()), op_dl, budget, false)
        },
    );
    let (zero_out, zero_err) = zero_budget.take_captured();
    assert_eq!(zero_status, 1);
    assert!(zero_out.len() <= STDOUT_CAP, "len={}", zero_out.len());
    assert!(!zero_out.contains(IFACE), "{zero_out}");
    assert!(!zero_out.contains("xdg-desktop-portal reads this at startup"), "{zero_out}");
    assert!(zero_err.contains("flea: portal configuration cleanup timed out"), "{zero_err}");
}
