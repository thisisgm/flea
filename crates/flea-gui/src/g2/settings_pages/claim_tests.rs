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
    claim.udiskie.facts = Some(Facts {
        installed: true,
        ..Facts::default()
    });
    claim.udiskie.start();
    let now = claim.udiskie.clone();
    claim.land(done);
    assert!(!claim.running);
    assert_eq!(claim.handler, DESKTOP);
    assert_eq!(claim.udiskie, now, "still running, at its own revision");
    assert_eq!(claim.revision, 2, "a read begun during the run is stale");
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
