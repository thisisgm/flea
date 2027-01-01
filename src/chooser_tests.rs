use super::conf::REPLACED;
use super::*;
use crate::backend::testdir::TestDir;
use std::fs;

const BOX_SHAPE: &str = "[preferred]\ndefault=hyprland;gtk\n";
const FOLIO_OMARCHY: &str = "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=folio;gtk\norg.freedesktop.impl.portal.Secret=gnome-keyring\n";
const CLAIMED_FOLIO: &str = "[preferred]\ndefault=hyprland;gtk\n# flea replaced: org.freedesktop.impl.portal.FileChooser=folio;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\norg.freedesktop.impl.portal.Secret=gnome-keyring\n";

#[test]
fn omarchy_folio_routing_is_restored_byte_for_byte() {
    let claimed = set_preferred(FOLIO_OMARCHY, IFACE, PREFERRED).expect("the Folio route changes");
    assert_eq!(claimed, CLAIMED_FOLIO);
    assert_eq!(set_preferred(&claimed, IFACE, PREFERRED), None);
    assert_eq!(
        drop_preferred(&claimed, IFACE).as_deref(),
        Some(FOLIO_OMARCHY)
    );
}

#[test]
fn off_restores_folio_in_the_desktop_file_and_removes_the_old_flea_file() {
    let dir = TestDir::new("chooser-folio-upgrade");
    let desktop = dir.file("hyprland-portals.conf", FOLIO_OMARCHY);
    let old_flea = "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    let plain = dir.file("portals.conf", old_flea);
    claim_chooser((desktop.clone(), true, None), PREFERRED).expect("claim effective desktop file");
    assert_eq!(fs::read_to_string(&desktop).expect("read claimed route"), CLAIMED_FOLIO);
    assert_eq!(fs::read_to_string(&plain).expect("read hidden route"), old_flea);
    release_chooser(dir.path()).expect("undo chooser claim");
    assert_eq!(fs::read_to_string(&desktop).expect("read restored route"), FOLIO_OMARCHY);
    assert!(!plain.exists());
}

#[test]
fn set_preferred_adds_the_key_without_touching_the_default() {
    let out = set_preferred(BOX_SHAPE, IFACE, PREFERRED).expect("the file gains a line");
    assert_eq!(
        out,
        "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n"
    );
}

#[test]
fn set_preferred_creates_the_group_when_the_file_has_another_one() {
    let out = set_preferred("[something]\nkey=value\n", IFACE, PREFERRED)
        .expect("the file gains a group");
    assert_eq!(
        out,
        "[something]\nkey=value\n[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n"
    );
}

#[test]
fn set_preferred_replaces_another_backend_and_answers_none_for_its_own() {
    let held = "[preferred]\norg.freedesktop.impl.portal.FileChooser=gtk\ndefault=hyprland\n";
    let out = set_preferred(held, IFACE, PREFERRED).expect("the value changes");
    assert_eq!(
        out,
        "[preferred]\n# flea replaced: org.freedesktop.impl.portal.FileChooser=gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\ndefault=hyprland\n"
    );
    assert_eq!(set_preferred(&out, IFACE, PREFERRED), None);
}

// The reported box: a desktop file routing the chooser to Nautilus, which the claim now edits in place.
const NAUTILUS: &str =
    "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=gnome;gtk\n";

#[test]
fn a_claim_and_its_undo_put_the_replaced_backend_back_byte_for_byte() {
    let claimed = set_preferred(NAUTILUS, IFACE, PREFERRED).expect("the value changes");
    assert_eq!(preferred_value(&claimed, IFACE).as_deref(), Some(PREFERRED));
    assert_eq!(drop_preferred(&claimed, IFACE).as_deref(), Some(NAUTILUS));
}

#[test]
fn a_second_claim_after_a_hand_edit_keeps_one_note_naming_the_latest_backend() {
    let claimed = set_preferred(NAUTILUS, IFACE, PREFERRED).expect("claimed");
    let edited = claimed.replace("FileChooser=flea;gtk", "FileChooser=kde");
    let again = set_preferred(&edited, IFACE, PREFERRED).expect("claimed again");
    assert_eq!(again.matches(REPLACED).count(), 1, "one note, not two: {:?}", again);
    assert!(again.contains("# flea replaced: org.freedesktop.impl.portal.FileChooser=kde\n"));
    let expected = edited.replace("# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\n", "");
    assert_eq!(drop_preferred(&again, IFACE).as_deref(), Some(expected.as_str()));
}

#[test]
fn an_undo_leaves_a_backend_the_user_chose_after_the_claim_alone() {
    let claimed = set_preferred(NAUTILUS, IFACE, PREFERRED).expect("claimed");
    let edited = claimed.replace("FileChooser=flea;gtk", "FileChooser=kde");
    assert_eq!(drop_preferred(&edited, IFACE), None);
}

#[test]
fn a_bare_flea_value_is_flea_s_own_and_never_saved_as_the_one_to_restore() {
    let bare = "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea\n";
    let out = set_preferred(bare, IFACE, PREFERRED).expect("the value changes");
    assert!(!out.contains(REPLACED), "{:?}", out);
    assert_eq!(
        drop_preferred(&out, IFACE).as_deref(),
        Some("[preferred]\n")
    );
}

#[test]
fn set_preferred_puts_the_key_inside_the_group_and_not_after_the_next_one() {
    let two = "[preferred]\ndefault=hyprland\n\n[other]\nkey=value\n";
    let out = set_preferred(two, IFACE, PREFERRED).expect("the file gains a line");
    assert_eq!(out, "[preferred]\ndefault=hyprland\n\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n[other]\nkey=value\n");
}

#[test]
fn drop_preferred_removes_only_fleas_line() {
    let held =
        "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    assert_eq!(
        drop_preferred(held, IFACE),
        Some("[preferred]\ndefault=hyprland;gtk\n".to_string())
    );
    assert_eq!(drop_preferred(BOX_SHAPE, IFACE), None);
    assert_eq!(drop_preferred("", IFACE), None);
}

#[test]
fn a_terminal_run_restarts_the_portal_and_a_piped_one_leaves_it_to_its_caller() {
    let calls = std::cell::Cell::new(0);
    let restart = |ok: bool| {
        let calls = &calls;
        move |_: &Path| {
            calls.set(calls.get() + 1);
            ok
        }
    };
    let systemctl = Some(Path::new("/fixture/systemctl"));
    assert_eq!(follow_line(true, None, restart(true)), SESSION_RESTART);
    assert_eq!(follow_line(false, None, restart(true)), SESSION_RESTART);
    assert_eq!(follow_line(false, systemctl, restart(true)), AT_STARTUP, "a piped run is told how to restart");
    assert_eq!(calls.get(), 0, "a piped run never restarts the portal");
    assert_eq!(follow_line(true, systemctl, restart(true)), RESTARTED);
    assert_eq!(follow_line(true, systemctl, restart(false)), AT_STARTUP, "a refused restart falls back to the command");
    assert_eq!(calls.get(), 2, "a terminal run restarts exactly once");
}

#[test]
fn drop_preferred_leaves_the_same_key_in_another_group_alone() {
    let elsewhere = "[other]\norg.freedesktop.impl.portal.FileChooser=gtk\n";
    assert_eq!(drop_preferred(elsewhere, IFACE), None);
}

#[test]
fn a_flea_spelled_value_keeps_the_note_naming_the_backend_before_it() {
    let noted = "[preferred]\n# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\norg.freedesktop.impl.portal.FileChooser=flea\n";
    let out = set_preferred(noted, IFACE, PREFERRED).expect("the value changes");
    assert!(
        out.contains("# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\n"),
        "{:?}",
        out
    );
    assert_eq!(
        drop_preferred(&out, IFACE).as_deref(),
        Some("[preferred]\norg.freedesktop.impl.portal.FileChooser=gnome;gtk\n")
    );
}

#[test]
fn an_undo_never_deletes_a_desktop_file_it_leaves_empty_but_does_delete_its_own() {
    let d = TestDir::new("chooser-release");
    let only_flea = "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    let desktop = d.file("hyprland-portals.conf", only_flea);
    let line = release_file(&desktop, false)
        .expect("released")
        .expect("a line");
    assert!(line.contains("Flea's line removed"), "{}", line);
    assert_eq!(
        fs::read_to_string(&desktop).expect("the user's file stays"),
        "[preferred]\n"
    );
    let plain = d.file("portals.conf", only_flea);
    release_file(&plain, true)
        .expect("released")
        .expect("a line");
    assert!(
        !plain.exists(),
        "Flea's own portals.conf goes when its line was all it held"
    );
}

#[test]
fn a_note_left_without_its_line_is_dropped_so_an_undo_restores_nothing_it_names() {
    let stale = "[preferred]\n# flea replaced: org.freedesktop.impl.portal.FileChooser=gnome;gtk\ndefault=hyprland;gtk\n";
    let out = set_preferred(stale, IFACE, PREFERRED).expect("the file gains a line");
    assert!(!out.contains(REPLACED), "{:?}", out);
    assert_eq!(
        drop_preferred(&out, IFACE).as_deref(),
        Some("[preferred]\ndefault=hyprland;gtk\n")
    );
}

#[test]
fn a_portal_file_that_cannot_be_read_says_why_in_words() {
    let dir = TestDir::new("chooserunreadable");
    // A folder where the file belongs: reading it is refused with a reason a person can act on.
    let folder = dir.dir("portals.conf");
    let expected = format!("{} could not be read: item is a folder", folder.display());
    assert_eq!(
        claim_chooser((folder.clone(), false, None), PREFERRED).unwrap_err(),
        expected
    );
    assert_eq!(release_file(&folder, true).unwrap_err(), expected);
}

// The rerun it asks for is the command the user ran: --picker alone must not be told to make Flea the default for everything.
#[test]
fn an_unknown_desktop_asks_for_the_command_the_user_ran() {
    let found = vec![
        PathBuf::from("/h/hyprland-portals.conf"),
        PathBuf::from("/h/sway-portals.conf"),
    ];
    for command in [
        "flea --picker",
        "flea --default",
        "flea --default --no-udiskie",
    ] {
        let asked = unknown_desktop(&found, command);
        assert!(
            asked.contains("reads /h/hyprland-portals.conf or /h/sway-portals.conf. "),
            "{}",
            asked
        );
        assert!(
            asked.ends_with(&format!("Run {} inside the desktop session.", command)),
            "{}",
            asked
        );
    }
    let claims = include_str!("claims.rs");
    assert_eq!(
        claims.matches("chooser::claim(\"flea --picker\")").count(),
        1,
        "the picker route names itself"
    );
    // One claim serves both default forms, and the pair above it holds the form the user ran with its own undo.
    assert_eq!(claims.matches("chooser::claim_before(command, op_deadline, &mut budget)").count(), 1);
    assert_eq!(
        claims.matches("chooser::claim(").count() + claims.matches("chooser::claim_before(").count(),
        2
    );
    let (_, chosen) = claims
        .split_once("let (command, undo) = if udiskie {")
        .expect("the default route picks its command by the udiskie choice");
    let (chosen, _) = chosen.split_once("};").expect("the end of the choice");
    let words: Vec<&str> = chosen.split('"').skip(1).step_by(2).collect();
    assert_eq!(
        words,
        [
            "flea --default",
            "flea --default off",
            "flea --default --no-udiskie",
            "flea --default off --no-udiskie",
        ]
    );
}

#[test]
fn desktop_fallbacks_change_only_the_chooser_and_survive_a_reclaim() {
    for (desktop, chain) in [
        ("KDE", "flea;kde;gtk"),
        ("ubuntu:GNOME", "flea;gnome;gtk"),
        ("GNOME-Classic:gnome", "flea;gnome;gtk"),
        ("Hyprland", "flea;gtk"),
        ("sway", "flea;gtk"),
        ("", "flea;gtk"),
    ] {
        assert_eq!(preferred_for(desktop), chain);
        let dir = TestDir::new("chooser-desktop-route");
        let path = dir.path().join("portals.conf");
        claim_chooser((path.clone(), false, None), preferred_for(desktop)).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{GROUP}\n{IFACE}={chain}\n")
        );

        fs::write(&path, FOLIO_OMARCHY).unwrap();
        claim_chooser((path.clone(), false, None), PREFERRED).unwrap();
        claim_chooser((path.clone(), false, None), chain).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            CLAIMED_FOLIO.replace("=flea;gtk", &format!("={chain}"))
        );
        release_chooser(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), FOLIO_OMARCHY);
    }
}

#[test]
fn claim_refuses_an_oversized_portal_template_without_an_override() {
    let dir = TestDir::new("chooser-oversized-template");
    let template = dir.join("vendor-portals.conf");
    fs::File::create(&template)
        .and_then(|file| file.set_len(TEMPLATE_LIMIT + 1))
        .expect("oversized template");
    let target = dir.join("gnome-portals.conf");
    let error = claim_chooser((target.clone(), true, Some(template)), PREFERRED)
        .expect_err("oversized template should be refused");
    assert!(error.contains(&format!("larger than {TEMPLATE_LIMIT} bytes")));
    assert!(!target.exists());
}

#[test]
fn oversized_portal_routes_are_bounded_in_output_but_preserved_on_disk() {
    let exact = "r".repeat(ROUTE_DISPLAY_MAX);
    assert_eq!(bound_route(&exact), Cow::Borrowed(exact.as_str()));
    let mut utf8 = "a".repeat(ROUTE_DISPLAY_MAX - 4);
    utf8.push('\u{20AC}');
    utf8.push_str(";gtk");
    let bounded = bound_route(&utf8);
    assert!(bounded.len() <= ROUTE_DISPLAY_MAX);
    assert!(bounded.ends_with("..."));
    assert!(!bounded.contains('\u{20AC}'));

    let long_route = format!("{};gtk", "x".repeat(4096));
    let dir = TestDir::new("chooser-long-route");
    let path = dir.file("portals.conf", &format!("{GROUP}\n{IFACE}={long_route}\n"));
    let claim_line = claim_chooser((path.clone(), false, None), PREFERRED).expect("claim");
    assert!(claim_line.len() < 1024, "len={}", claim_line.len());
    assert!(claim_line.contains("... before"), "{claim_line}");
    let release_line = release_chooser(dir.path()).expect("release");
    assert!(release_line.len() < 1024, "len={}", release_line.len());
    assert!(release_line.contains("... put back in "), "{release_line}");
    assert_eq!(
        fs::read_to_string(&path).expect("restored exact route"),
        format!("{GROUP}\n{IFACE}={long_route}\n")
    );
}

#[test]
fn many_portal_files_summarize_output_while_restoring_every_file_and_bounding_unknown_desktop() {
    let dir = TestDir::new("chooser-200-files");
    let route = "r".repeat(300);
    let claimed = format!("{GROUP}\n# flea replaced: {IFACE}={route}\n{IFACE}={PREFERRED}\n");
    let expected = format!("{GROUP}\n{IFACE}={route}\n");
    let mut paths = Vec::with_capacity(200);
    for i in 0..200 {
        paths.push(dir.file(&format!("d{i:03}-portals.conf"), &claimed));
    }
    let unknown = unknown_desktop(&paths, "flea --default");
    assert!(unknown.len() < 1024, "len={}", unknown.len());
    assert!(unknown.contains("(and 197 more)"), "{unknown}");

    let report = release_chooser(dir.path()).expect("release 200 files");
    assert!(report.len() <= CHOOSER_REPORT_MAX, "len={}", report.len());
    assert!(report.contains("more portal files updated"), "{report}");
    for path in &paths {
        assert_eq!(fs::read_to_string(path).unwrap(), expected);
    }
}

#[test]
fn partial_routing_timeout_preserves_report_and_restart_guidance() {
    let dir = TestDir::new("chooser-partial-timeout");
    let first = dir.file("a-portals.conf", CLAIMED_FOLIO);
    let second = dir.file("b-portals.conf", CLAIMED_FOLIO);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ticks = 0usize;
    let routing = release_chooser_with(dir.path(), Some(deadline), || {
        ticks += 1;
        if ticks == 1 { deadline - Duration::from_secs(1) } else { deadline }
    });
    assert_eq!(fs::read_to_string(&first).unwrap(), FOLIO_OMARCHY);
    assert_eq!(fs::read_to_string(&second).unwrap(), CLAIMED_FOLIO);
    assert!(routing.report.as_deref().is_some_and(|r| r.contains("folio;gtk put back in") && r.contains("a-portals.conf")));
    assert_eq!(routing.error.as_deref(), Some("portal configuration cleanup timed out"));

    let mut budget = StreamBudget::buffered();
    let status = report_with(routing, Ok("window: skipped".into()), deadline, &mut budget, false);
    let (stdout, stderr) = budget.take_captured();
    assert_eq!(status, 1);
    assert!(stdout.contains("folio;gtk put back in") && stdout.contains("a-portals.conf"), "{stdout}");
    assert!(stdout.contains("xdg-desktop-portal reads this at startup"), "{stdout}");
    assert!(stderr.contains("flea: portal configuration cleanup timed out"), "{stderr}");

    let zero = release_chooser_before(dir.path(), Some(Instant::now()));
    assert!(zero.report.is_none() && zero.error.is_some());
    let mut zero_budget = StreamBudget::buffered();
    let zero_status = report_with(zero, Ok("window: skipped".into()), Instant::now(), &mut zero_budget, false);
    let (zero_out, zero_err) = zero_budget.take_captured();
    assert_eq!(zero_status, 1);
    assert!(!zero_out.contains("xdg-desktop-portal reads this at startup"), "{zero_out}");
    assert!(zero_err.contains("timed out"), "{zero_err}");
}

#[path = "chooser_inheritance_tests.rs"]
mod inheritance;
