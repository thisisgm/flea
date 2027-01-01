use super::*;
use flea::udiskierule::{Config, Facts};

fn hint_label(rows: &[Row]) -> Option<&Text> {
    rows.iter()
        .find(|row| row.kind == Kind::Hint)
        .map(|row| &row.label)
}

fn drive_with(facts: Facts) -> Udiskie {
    Udiskie {
        facts: Some(facts),
        ..Udiskie::default()
    }
}

#[test]
fn the_about_claim_rows_offer_the_drive_switch_right_under_make_default() {
    let rows = Claim::default().rows();
    let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["makeDefault", "unlockEncryptedDrives", ""]);
    let drive = &rows[1];
    assert_eq!(drive.kind, Kind::Check);
    assert_eq!(drive.glyph, "drive-unlock");
    assert!(!drive.on);
    assert!(drive.inert, "nothing to press until the config is read");
    assert_eq!(
        hint_label(&rows[2..]),
        Some(&Text::Key("settings.default.udiskie_off"))
    );
}

#[test]
fn a_claimed_udiskie_config_ticks_the_drive_switch_and_states_it() {
    let drive = drive_with(Facts {
        installed: true,
        config: Config::Flea,
        ..Facts::default()
    });
    let rows = drive.rows();
    assert!(rows[0].on);
    assert!(!rows[0].inert);
    assert_eq!(rows[1].label, Text::Key("settings.default.udiskie_on"));
    assert_eq!(rows[1].role, Role::Foreground);
}

#[test]
fn a_released_udiskie_config_explains_the_switch_in_calm_ink() {
    let drive = drive_with(Facts {
        installed: true,
        ..Facts::default()
    });
    let rows = drive.rows();
    assert!(!rows[0].on);
    assert!(!rows[0].inert);
    assert_eq!(rows[1].label, Text::Key("settings.default.udiskie_off"));
    assert_eq!(rows[1].role, Role::None);
    assert!(!rows[1].elide_right, "the explanation wraps, never cut");
}

#[test]
fn absent_udiskie_disables_the_switch_and_says_so() {
    let drive = drive_with(Facts::default());
    let rows = drive.rows();
    assert!(rows[0].inert);
    assert_eq!(rows[1].label, Text::Key("settings.default.udiskie_absent"));
    assert_eq!(rows[1].role, Role::Foreground);
}

#[test]
fn a_user_owned_udiskie_config_disables_the_switch_and_says_so() {
    let drive = drive_with(Facts {
        installed: true,
        config: Config::User,
        ..Facts::default()
    });
    let rows = drive.rows();
    assert!(!rows[0].on);
    assert!(rows[0].inert);
    assert_eq!(rows[1].label, Text::Key("settings.default.udiskie_owned"));
    assert_eq!(rows[1].role, Role::Foreground);
}

#[test]
fn the_drive_switch_starts_one_run_at_a_time_in_the_right_direction() {
    let mut drive = Udiskie::default();
    assert_eq!(drive.start(), None, "an unread config has no direction yet");
    let mut facts = Facts {
        installed: true,
        ..Facts::default()
    };
    drive.facts = Some(facts);
    assert_eq!(drive.start(), Some(true));
    assert!(drive.claiming && drive.running && drive.inert());
    assert_eq!(
        drive.note,
        Some((Text::Key("settings.default.udiskie_working"), Role::None))
    );
    assert_eq!(drive.start(), None);

    drive.running = false;
    facts.config = Config::Flea;
    drive.facts = Some(facts);
    drive.note = None;
    assert_eq!(drive.start(), Some(false));
    assert!(!drive.claiming && drive.running);
}

#[test]
fn a_udiskie_on_another_config_states_it_and_only_a_written_rule_can_be_taken_back() {
    for (config, claimed) in [(Config::Absent, false), (Config::Flea, true)] {
        let drive = drive_with(Facts {
            installed: true,
            config,
            custom_config: true,
        });
        let rows = drive.rows();
        assert_eq!(rows[0].on, claimed);
        assert_eq!(rows[0].inert, !claimed);
        assert_eq!(rows[1].label, Text::Key("settings.default.udiskie_owned"));
    }
}

#[test]
fn a_landed_default_run_keeps_the_drive_switch_as_it_stands_now() {
    let mut claim = Claim {
        packaged: true,
        ..Claim::default()
    };
    claim.start();
    let mut done = claim.clone();
    done.running = false;
    done.handler = DESKTOP.into();
    done.trash_handler = DESKTOP.into();
    claim.udiskie.facts = Some(Facts {
        installed: true,
        ..Facts::default()
    });
    claim.udiskie.start();
    let now = claim.udiskie.clone();
    assert!(!claim.land(done));
    assert!(!claim.running);
    assert_eq!(claim.handler, DESKTOP);
    assert_eq!(claim.trash_handler, DESKTOP);
    assert_eq!(claim.udiskie, now, "still running, at its own revision");
    assert_eq!(claim.revision, 2, "a read begun during the run is stale");
}

#[test]
fn make_default_surfaces_full_partial_and_unclaimed_states_honestly() {
    // Unclaimed: unchecked, toggling starts a claim.
    let mut unclaimed = Claim {
        handler: "folio.desktop".into(),
        trash_handler: "folio.desktop".into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert!(!unclaimed.claimed());
    assert!(!unclaimed.rows()[0].on);
    assert_eq!(unclaimed.start(), Some(true));

    // Partial (upgraded user with inode/directory claimed, x-scheme-handler/trash not claimed):
    // NOT shown as fully claimed, and toggling claims/repairs both without first releasing.
    let mut partial_dir_only = Claim {
        handler: DESKTOP.into(),
        trash_handler: "folio.desktop".into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert!(!partial_dir_only.claimed());
    assert!(!partial_dir_only.rows()[0].on);
    assert_eq!(partial_dir_only.start(), Some(true));

    // Partial (trash-only): also unchecked, toggling claims both.
    let mut partial_trash_only = Claim {
        handler: "folio.desktop".into(),
        trash_handler: DESKTOP.into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert!(!partial_trash_only.claimed());
    assert!(!partial_trash_only.rows()[0].on);
    assert_eq!(partial_trash_only.start(), Some(true));

    // Partial (MIME handlers claimed, Omarchy dock still pins folio/Nautilus):
    // unchecked, toggling claims/repairs without first releasing.
    let mut unclaimed_dock = Claim {
        handler: DESKTOP.into(),
        trash_handler: DESKTOP.into(),
        dock_default_unclaimed: true,
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert!(!unclaimed_dock.claimed());
    assert!(!unclaimed_dock.rows()[0].on);
    assert_eq!(unclaimed_dock.start(), Some(true));

    // Full: both MIME types are Flea and no default dock pin remains -> checked, toggling releases.
    let mut full = Claim {
        handler: DESKTOP.into(),
        trash_handler: DESKTOP.into(),
        dock_default_unclaimed: false,
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert!(full.claimed());
    assert!(full.rows()[0].on);
    assert_eq!(full.start(), Some(false));
}

#[test]
fn a_landed_drive_run_makes_every_earlier_read_stale() {
    let mut drive = drive_with(Facts {
        installed: true,
        ..Facts::default()
    });
    drive.start();
    let during = drive.revision;
    let mut done = drive.clone();
    done.running = false;
    done.note = Some((Text::data("udiskie refused"), Role::Error));
    drive.land(done.clone());
    assert_ne!(drive.revision, during);
    done.revision = drive.revision;
    assert_eq!(
        drive, done,
        "only the revision differs from the run's own result"
    );
}

#[test]
fn per_open_read_generation_guards_stale_callbacks_and_pending_clicks() {
    let mut claim = Claim {
        handler: DESKTOP.into(),
        trash_handler: DESKTOP.into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    let rev = claim.revision;
    let gen_a = claim.begin_read();
    assert_eq!(
        claim.revision, rev,
        "begin_read must not advance action revision"
    );
    assert!(claim.read_pending() && claim.inert());
    assert_eq!(claim.start(), None, "cannot click while read is pending");
    assert!(claim.rows()[0].inert);

    // Packaged landing alone must NOT enable the row before handler/dock facts arrive.
    assert!(claim.apply_packaged(gen_a, rev, true));
    assert!(claim.read_pending() && claim.inert());
    assert_eq!(claim.start(), None);

    // Reopen as B before A's handlers return.
    let gen_b = claim.begin_read();
    assert_ne!(gen_b, gen_a);
    assert_eq!(claim.revision, rev);
    assert!(claim.apply_packaged(gen_b, rev, true));
    assert!(claim.apply_handlers(
        gen_b,
        rev,
        DESKTOP.into(),
        DESKTOP.into(),
        true,
        "Flea".into(),
    ));
    assert!(!claim.read_pending() && !claim.inert());
    assert!(claim.dock_default_unclaimed && !claim.claimed());

    // Stale A arriving after B is rejected and cannot flip the switch back ON.
    assert!(!claim.apply_handlers(
        gen_a,
        rev,
        DESKTOP.into(),
        DESKTOP.into(),
        false,
        "Flea".into(),
    ));
    assert!(claim.dock_default_unclaimed && !claim.claimed());
    assert_eq!(
        claim.start(),
        Some(true),
        "click repairs instead of releasing"
    );

    // Reopening during a running action advances read_generation and forces a fresh read on land().
    let running_rev = claim.revision;
    let mut done = claim.clone();
    done.running = false;
    done.dock_default_unclaimed = false;
    done.note = Some((Text::Key("settings.default.portal"), Role::Foreground));
    let gen_c = claim.begin_read();
    assert_eq!(claim.revision, running_rev);
    assert!(
        claim.land(done),
        "reopen during running action must mark snapshot superseded"
    );
    assert!(!claim.running);
    assert!(
        claim.read_pending() && claim.inert(),
        "row must stay inert until the fresh read for gen_c completes"
    );
    assert_eq!(
        claim.note,
        Some((Text::Key("settings.default.portal"), Role::Foreground)),
        "action note is still delivered once"
    );
    assert_eq!(claim.read_generation, gen_c);
    assert_eq!(claim.revision, running_rev + 1);

    // Fresh read for gen_c lands and enables the row with current dock state while keeping note.
    assert!(claim.apply_packaged(gen_c, running_rev + 1, true));
    assert!(claim.inert());
    assert!(claim.apply_handlers(
        gen_c,
        running_rev + 1,
        DESKTOP.into(),
        DESKTOP.into(),
        true,
        "Flea".into(),
    ));
    assert!(!claim.read_pending() && !claim.inert());
    assert!(claim.dock_default_unclaimed && !claim.claimed());
    assert_eq!(claim.start(), Some(true));

    // Normal completion without reopen clears read_pending immediately.
    let mut done_clean = claim.clone();
    done_clean.running = false;
    done_clean.dock_default_unclaimed = false;
    assert!(!claim.land(done_clean));
    assert!(!claim.running && !claim.read_pending() && !claim.inert() && claim.claimed());
}
