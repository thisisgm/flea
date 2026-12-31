// Unit tests for shadow override parsers, menu prefix classification, and root deduplication.
use super::*;

#[test]
fn mimeapps_and_defaults_list_parsers_match_xdg_mime_conservatively() {
    let (m, t) = ("x-scheme-handler/trash", DESKTOP_ID);
    for yes in [
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        "[Default Applications]\n  x-scheme-handler/trash = com.thisisgm.flea.desktop;\r\n",
        "[Default Applications]extra\nx-scheme-handler/trash=other.desktop;com.thisisgm.flea.desktop\\;\n",
        "[Default Applications]\n  [Other]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        "[Default Applications]\nx-scheme-handler/trash=\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    ] {
        assert!(mimeapps_override_names(yes, m, t), "expected mimeapps match: {yes}");
    }
    for no in [
        "[Default Applications]\n# x-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        "[Added Associations]\nx-scheme-handler/trash=com.thisisgm.flea.desktop;\n",
        "[Default Applications]\nx-scheme-handler/trash=not-com.thisisgm.flea.desktop;com.thisisgm.flea.desktop.bak\n",
        "[Default Applications Extra]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    ] {
        assert!(!mimeapps_override_names(no, m, t), "unexpected mimeapps match: {no}");
    }
    for yes in [
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        "x-scheme-handler/trash=other.desktop;com.thisisgm.flea.desktop;\n",
        "  x-scheme-handler/trash = com.thisisgm.flea.desktop\r\n",
        "#x-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        "x-scheme-handler/trash=com.thisisgm.flea.desktop=garbage\n",
        "x-scheme-handler/trash=com.thisisgm.flea.desktop\\c;rival.desktop\n",
        "foo=com.thisisgm.flea.desktop;x-scheme-handler/trash=rival.desktop\n",
    ] {
        assert_eq!(defaults_list_check(yes, m, t), FileCheck::Named, "{yes}");
    }
    assert_eq!(
        defaults_list_check("x-scheme-handler/trash=com\\056thisisgm.flea.desktop\n", m, t),
        FileCheck::Unreadable
    );
    for no in [
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\n",
        "[Default Applications]\nx-scheme-handler/trash=folio.desktop\n",
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop.bak\n",
    ] {
        assert_eq!(defaults_list_check(no, m, t), FileCheck::Clean, "{no}");
    }
}

#[test]
fn menu_prefix_classification_handles_subdirs_and_rejects_escapes() {
    assert!(matches!(classify_menu_prefix(None), MenuPrefix::None));
    assert!(matches!(classify_menu_prefix(Some(OsString::from(""))), MenuPrefix::None));
    assert!(matches!(classify_menu_prefix(Some(OsString::from("gnome-"))), MenuPrefix::Safe(_)));
    assert!(matches!(
        classify_menu_prefix(Some(OsString::from("menus/gnome-"))),
        MenuPrefix::Safe(_)
    ));
    assert!(matches!(
        classify_menu_prefix(Some(OsString::from("/etc/gnome-"))),
        MenuPrefix::Unsafe(_)
    ));
    assert!(matches!(
        classify_menu_prefix(Some(OsString::from("../escape-"))),
        MenuPrefix::Unsafe(_)
    ));
    assert!(matches!(
        classify_menu_prefix(Some(OsString::from("menus/../escape-"))),
        MenuPrefix::Unsafe(_)
    ));
    assert!(matches!(
        classify_menu_prefix(Some(OsString::from(".."))),
        MenuPrefix::Unsafe(_)
    ));
    let huge = format!("/{}", "a".repeat(65_535));
    let bounded = crate::claims::bound_utf8(&huge, 256);
    assert_eq!(bounded.len(), 256);
    assert!(bounded.starts_with("/aaa"));
    assert!(bounded.ends_with("..."));
}

#[test]
fn duplicate_desktop_tokens_scan_once_and_honor_deadline() {
    use crate::backend::testdir::TestDir;
    use std::time::{Duration, Instant};

    let dir = TestDir::new("shadow-dedup-deadline");
    let big = "\n".repeat(1024 * 1024);
    dir.file("t-mimeapps.list", &big);
    let hypr = dir.file(
        "hyprland-mimeapps.list",
        "[Default Applications]\ninode/directory=folio.desktop\n",
    );
    let mut repeated = vec!["T"; 60_000].join(":");
    repeated.push_str(":t:Hyprland");
    let started = Instant::now();
    let found = shadowing_mimeapps_for_before(
        dir.path(),
        &repeated,
        MIME,
        "folio.desktop",
        Some(started + Duration::from_secs(5)),
    );
    assert_eq!(found, Some(hypr));
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());

    // An already-expired deadline skips optional shadowing scans immediately.
    assert_eq!(
        shadowing_mimeapps_for_before(
            dir.path(),
            "Hyprland",
            MIME,
            "folio.desktop",
            Some(Instant::now()),
        ),
        None
    );
}

#[test]
fn validate_and_override_walks_fail_closed_on_deadline_expiry() {
    use crate::backend::testdir::TestDir;
    use std::time::{Duration, Instant};

    let dir = TestDir::new("shadow-walk-deadline");
    let mimeapps = dir.file("mimeapps.list", "[Default Applications]\n");
    let expired = Some(Instant::now());
    let err = validate_resolver_inputs_before(&mimeapps, "Test", expired)
        .expect_err("expired validation must refuse");
    assert!(err.contains("timed out"), "{err}");
    assert_eq!(
        check_external_override_before(&mimeapps, "Test", MIME, DESKTOP_ID, expired),
        OverrideState::TimedOut
    );

    let desktops: String = (0..5000).map(|i| format!("t{i:04}")).collect::<Vec<_>>().join(":");
    let started = Instant::now();
    let tight = Some(started + Duration::from_millis(2));
    let err = validate_resolver_inputs_before(&mimeapps, &desktops, tight)
        .expect_err("tight validation deadline must fail closed");
    assert!(err.contains("timed out"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());

    let started = Instant::now();
    let tight = Some(started + Duration::from_millis(2));
    assert_eq!(
        check_external_override_before(&mimeapps, &desktops, MIME, DESKTOP_ID, tight),
        OverrideState::TimedOut
    );
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
}
