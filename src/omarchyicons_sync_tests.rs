use super::state::PENDING_MARK;
use super::*;

const OLD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- old flea --></svg>\n";
const CUSTOM: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- user --></svg>\n";

fn both() -> Fixture {
    Fixture::new(&["papercraft", "arcade"])
}

fn template(fx: &Fixture, set: &str, file: &str) -> PathBuf {
    fx.user().join(set).join(file)
}

fn assert_all_installed(fx: &Fixture) {
    for (set, file, body) in TEMPLATES {
        assert_eq!(
            fs::read_to_string(template(fx, set, file)).unwrap(),
            body,
            "{set}/{file}"
        );
    }
}

fn put(fx: &Fixture, set: &str, file: &str, body: &str) -> PathBuf {
    fs::create_dir_all(fx.user().join(set)).unwrap();
    let path = template(fx, set, file);
    fs::write(&path, body).unwrap();
    path
}

fn ship(fx: &Fixture, set: &str, file: &str) {
    fs::write(fx.system().join("icons").join(set).join(file), "stock").unwrap();
}

#[test]
fn a_fresh_omarchy_syncs_once_and_the_next_launch_touches_nothing() {
    let fx = both();
    assert_eq!(
        fx.sync().unwrap(),
        "icons: installed 4 templates (papercraft, arcade)"
    );
    assert_all_installed(&fx);
    assert_eq!(fx.calls(), 1);
    assert!(!fx.state().join(PENDING).exists());

    let record = fs::metadata(fx.record()).unwrap().modified().unwrap();
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 1, "a clean launch starts no helper");
    assert_eq!(
        fs::metadata(fx.record()).unwrap().modified().unwrap(),
        record
    );
    assert_eq!(fx.claim().unwrap(), ALREADY_INSTALLED);
    assert_eq!(fx.release().unwrap(), "icons: removed 4 templates");
}

#[test]
fn an_upgrade_refreshes_a_recorded_template_and_its_hash() {
    let fx = Fixture::new(&["papercraft"]);
    let icon = put(&fx, "papercraft", ICON_FILE, OLD);
    fx.seed_record(&format!(
        "{MARK}\npapercraft/{ICON_FILE} {}\n",
        template_hash(OLD.as_bytes())
    ));
    fx.sync().unwrap();
    assert_eq!(fs::read_to_string(&icon).unwrap(), TEMPLATES[0].2);
    let hash = template_hash(TEMPLATES[0].2.as_bytes());
    assert!(fs::read_to_string(fx.record()).unwrap().contains(&hash));
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 1);
}

#[test]
fn an_identical_template_flea_never_recorded_stays_the_users() {
    for explicit in [false, true] {
        let fx = Fixture::new(&["papercraft"]);
        let own = put(&fx, "papercraft", ICON_FILE, TEMPLATES[0].2);
        if explicit { fx.claim() } else { fx.sync() }.unwrap();
        assert!(!fs::read_to_string(fx.record())
            .unwrap()
            .contains(&format!("/{ICON_FILE} ")));
        fx.release().unwrap();
        assert!(own.is_file(), "off removes only what Flea recorded");
    }
}

#[test]
fn a_users_plain_svg_and_custom_template_are_never_covered() {
    let fx = both();
    let svg = put(&fx, "papercraft", "com.thisisgm.flea.svg", CUSTOM);
    let custom = put(&fx, "arcade", LOGO_FILE, CUSTOM);
    assert_eq!(
        fx.sync().unwrap(),
        "icons: installed 2 templates (papercraft, arcade), left 2 user templates alone"
    );
    assert!(!template(&fx, "papercraft", ICON_FILE).exists());
    assert_eq!(fs::read_to_string(&svg).unwrap(), CUSTOM);
    assert_eq!(fs::read_to_string(&custom).unwrap(), CUSTOM);

    // A plain SVG added later wins too, because the template above it goes.
    let later = put(&fx, "arcade", "com.thisisgm.flea.svg", CUSTOM);
    assert!(fx
        .sync()
        .unwrap()
        .contains("removed 1 template another Flea icon replaces"));
    assert!(!template(&fx, "arcade", ICON_FILE).exists());
    assert_eq!(fs::read_to_string(&later).unwrap(), CUSTOM);
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
}

#[test]
fn a_template_the_user_edited_or_deleted_is_not_brought_back() {
    let fx = both();
    fx.sync().unwrap();
    let edited = put(&fx, "papercraft", ICON_FILE, CUSTOM);
    let deleted = template(&fx, "arcade", ICON_FILE);
    fs::remove_file(&deleted).unwrap();
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    fs::remove_file(&edited).unwrap();
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert!(!edited.exists() && !deleted.exists());
    assert_eq!(fx.calls(), 1);

    fx.claim().unwrap();
    assert_all_installed(&fx);
}

#[test]
fn a_linked_user_template_does_not_hold_back_the_others() {
    let fx = both();
    let own = fx.root.file("dotfiles.svg.tpl", CUSTOM);
    fs::create_dir_all(fx.user().join("papercraft")).unwrap();
    symlink(&own, template(&fx, "papercraft", ICON_FILE)).unwrap();
    assert!(fx.sync().unwrap().contains("installed 3 templates"));
    assert_eq!(fs::read_to_string(&own).unwrap(), CUSTOM);
    assert!(template(&fx, "papercraft", ICON_FILE).is_symlink());
}

#[test]
fn off_removes_flea_templates_and_holds_until_an_explicit_run() {
    let fx = both();
    fx.sync().unwrap();
    assert_eq!(fx.release().unwrap(), "icons: removed 4 templates");
    assert!(fx.opt_out().is_file());
    assert_eq!(fx.sync().unwrap(), OPTED_OUT);
    // A launch that passed its first check before the off still stops under the lock.
    assert_eq!(claim_with(&fx.site(), Mode::Sync).unwrap(), OPTED_OUT);
    assert!(!fx.user().exists());
    assert_eq!(fx.calls(), 2);

    fx.claim().unwrap();
    assert!(!fx.opt_out().exists());
    assert_all_installed(&fx);
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
}

#[test]
fn off_before_any_install_and_without_omarchy_still_holds() {
    let mut fx = both();
    let helper = std::mem::replace(&mut fx.program, fx.root.join("missing-helper"));
    assert_eq!(fx.release().unwrap(), NO_RECORD);
    assert!(fx.opt_out().is_file());
    fx.program = helper;
    assert_eq!(fx.sync().unwrap(), OPTED_OUT);
    assert!(!fx.user().exists());

    // Asking for the icons before Omarchy can draw them ends the opt-out all the same.
    let helper = std::mem::replace(&mut fx.program, fx.root.join("missing-helper"));
    assert_eq!(fx.claim().unwrap(), SKIPPED);
    assert!(!fx.opt_out().exists());
    fx.program = helper;
    fx.sync().unwrap();
    assert_all_installed(&fx);
}

#[test]
fn an_off_that_fails_keeps_the_icons_and_still_stops_the_next_sync() {
    let fx = both();
    fx.sync().unwrap();
    fx.root.file("fail-helper", "");
    assert!(fx.release().unwrap_err().contains("exit status: 27"));
    assert_all_installed(&fx);
    assert_eq!(fx.sync().unwrap(), OPTED_OUT);
}

#[test]
fn sync_runs_only_for_a_built_in_set_in_use() {
    let fx = both();
    for (name, runs) in [
        ("original\n", false),
        ("my-set\n", false),
        ("arcade\n", true),
    ] {
        fx.root.file("icons.name", name);
        let line = fx.sync().unwrap();
        assert_eq!(line == OTHER_SET, !runs, "{name}: {line}");
        assert_eq!(fx.user().exists(), runs, "{name}");
        assert_eq!(fx.state().exists(), runs, "{name}");
    }
    assert_all_installed(&fx);

    let mut absent = both();
    absent.program = absent.root.join("missing-helper");
    assert_eq!(absent.sync().unwrap(), SKIPPED);
    assert!(!absent.state().exists());
}

#[test]
fn icons_omarchy_ships_replace_unchanged_flea_templates() {
    let fx = both();
    fx.sync().unwrap();
    let edited = put(&fx, "arcade", ICON_FILE, CUSTOM);
    ship(&fx, "papercraft", ICON_FILE);
    ship(&fx, "papercraft", "com.thisisgm.flea-logo.svg");
    ship(&fx, "arcade", ICON_FILE);
    assert_eq!(
        fx.sync().unwrap(),
        "icons: synced 2 templates (arcade), removed 2 templates another Flea icon replaces, left 1 user template alone"
    );
    assert!(!fx.user().join("papercraft").exists());
    assert_eq!(fs::read_to_string(&edited).unwrap(), CUSTOM);
    assert_eq!(fx.calls(), 2);
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);

    let stock = Fixture::new(&["papercraft"]);
    ship(&stock, "papercraft", ICON_FILE);
    ship(&stock, "papercraft", LOGO_FILE);
    assert_eq!(stock.sync().unwrap(), UP_TO_DATE);
    assert_eq!(stock.claim().unwrap(), OMARCHY_SHIPS);
    assert!(!stock.user().exists());
    assert_eq!(stock.calls(), 0);
}

#[test]
fn a_failed_retirement_puts_the_template_back() {
    let fx = Fixture::new(&["papercraft"]);
    fx.sync().unwrap();
    let record = fs::read(fx.record()).unwrap();
    ship(&fx, "papercraft", ICON_FILE);
    ship(&fx, "papercraft", LOGO_FILE);
    fx.root.file("fail-helper", "");
    assert!(fx.sync().unwrap_err().contains("exit status: 27"));
    for (set, file, body) in &TEMPLATES[..2] {
        assert_eq!(fs::read_to_string(template(&fx, set, file)).unwrap(), *body);
    }
    assert_eq!(fs::read(fx.record()).unwrap(), record);
    assert!(!fx.state().join(PENDING).exists());

    fs::remove_file(fx.root.join("fail-helper")).unwrap();
    assert_eq!(
        fx.sync().unwrap(),
        "icons: removed 2 templates another Flea icon replaces"
    );
    assert!(!fx.record().exists() && !fx.user().exists());
}

#[test]
fn a_run_cut_off_before_the_redraw_is_finished_by_the_next() {
    let fx = both();
    fx.sync().unwrap();
    // What a process killed between its record and the helper leaves behind.
    fs::write(fx.state().join(PENDING), format!("{PENDING_MARK}\n")).unwrap();
    fx.sync().unwrap();
    assert_eq!(fx.calls(), 2);
    assert!(!fx.state().join(PENDING).exists());
    assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
    assert_eq!(fx.calls(), 2);
}
