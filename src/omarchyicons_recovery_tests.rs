use super::state::PENDING_MARK;
use super::*;
use std::cell::RefCell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

const OLD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- old flea --></svg>\n";
const CUSTOM: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- user --></svg>\n";

thread_local! {
    static AFTER_WRITES: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

pub(in super::super) fn run_after_writes() {
    if let Some(stop) = AFTER_WRITES.with_borrow_mut(Option::take) {
        stop();
    }
}

// Ends a run between its last template write and its record, with no rollback, as a kill would.
fn cut_off(fx: &Fixture, mode: Mode) {
    AFTER_WRITES.with_borrow_mut(|slot| {
        assert!(slot
            .replace(Box::new(|| resume_unwind(Box::new("cut off"))))
            .is_none());
    });
    let run = catch_unwind(AssertUnwindSafe(|| claim_with(&fx.site(), mode)));
    assert!(run.is_err(), "the run must stop before its record");
    assert!(fx.state().join(PENDING).is_file());
    assert_eq!(fx.calls(), 0);
}

fn icon(fx: &Fixture) -> PathBuf {
    fx.user().join("papercraft").join(ICON_FILE)
}

fn logo(fx: &Fixture) -> PathBuf {
    fx.user().join("papercraft").join(LOGO_FILE)
}

fn put(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn assert_text(path: &Path, body: &str) {
    assert_eq!(fs::read_to_string(path).unwrap(), body);
}

fn line(file: &str, body: &str) -> String {
    format!("papercraft/{file} {}\n", template_hash(body.as_bytes()))
}

// An older Flea's icon and logo, both recorded.
fn upgrade() -> Fixture {
    let fx = Fixture::new(&["papercraft"]);
    put(&icon(&fx), OLD);
    put(&logo(&fx), OLD);
    fx.seed_record(&format!(
        "{MARK}\n{}{}",
        line(LOGO_FILE, OLD),
        line(ICON_FILE, OLD)
    ));
    fx
}

fn assert_finished(fx: &Fixture) {
    assert_text(&icon(fx), TEMPLATES[0].2);
    assert_text(&logo(fx), TEMPLATES[1].2);
    let record = fs::read_to_string(fx.record()).unwrap();
    assert!(record.contains(&line(ICON_FILE, TEMPLATES[0].2)));
    assert!(record.contains(&line(LOGO_FILE, TEMPLATES[1].2)));
    assert!(!fx.state().join(PENDING).exists());
}

#[test]
fn an_install_cut_off_before_its_record_is_finished_by_the_next_run() {
    for mode in [Mode::Sync, Mode::Explicit] {
        let fx = Fixture::new(&["papercraft"]);
        cut_off(&fx, mode);
        assert!(!fx.record().exists());
        fx.sync().unwrap();
        assert_finished(&fx);
        assert_eq!(fx.calls(), 1, "the cut-off run never redrew");
        assert_eq!(fx.sync().unwrap(), UP_TO_DATE);
        assert_eq!(fx.release().unwrap(), "icons: removed 2 templates");
        assert!(!fx.user().exists());
    }
}

#[test]
fn an_upgrade_cut_off_before_its_record_is_finished_by_the_next_run() {
    let fx = upgrade();
    cut_off(&fx, Mode::Sync);
    assert_text(&icon(&fx), TEMPLATES[0].2);
    assert!(fs::read_to_string(fx.record())
        .unwrap()
        .contains(&line(ICON_FILE, OLD)));
    fx.sync().unwrap();
    assert_finished(&fx);
    assert_eq!(fx.release().unwrap(), "icons: removed 2 templates");
    assert!(!fx.user().exists());
}

#[test]
fn off_removes_what_a_cut_off_install_or_upgrade_wrote() {
    for fx in [Fixture::new(&["papercraft"]), upgrade()] {
        cut_off(&fx, Mode::Sync);
        assert_eq!(fx.release().unwrap(), "icons: removed 2 templates");
        assert!(!fx.user().exists());
        assert!(!fx.record().exists() && !fx.state().join(PENDING).exists());
        assert_eq!(fx.sync().unwrap(), OPTED_OUT);
    }
}

#[test]
fn recovery_never_takes_over_a_users_template() {
    for off in [false, true] {
        // One custom template was there before the cut-off run; the other was edited after it.
        let fx = Fixture::new(&["papercraft"]);
        put(&logo(&fx), CUSTOM);
        cut_off(&fx, Mode::Sync);
        let pending = fs::read_to_string(fx.state().join(PENDING)).unwrap();
        assert!(!pending.contains(LOGO_FILE), "{pending}");
        put(&icon(&fx), CUSTOM);
        if off { fx.release() } else { fx.sync() }.unwrap();
        assert_text(&icon(&fx), CUSTOM);
        assert_text(&logo(&fx), CUSTOM);
        assert!(!fx.record().exists() && !fx.state().join(PENDING).exists());
    }
}

#[test]
fn an_identical_user_template_a_cut_off_run_left_alone_stays_the_users() {
    let fx = Fixture::new(&["papercraft"]);
    put(&icon(&fx), TEMPLATES[0].2);
    cut_off(&fx, Mode::Sync);
    fx.sync().unwrap();
    assert!(!fs::read_to_string(fx.record())
        .unwrap()
        .contains(&format!("/{ICON_FILE} ")));
    assert_eq!(fx.release().unwrap(), "icons: removed 1 template");
    assert_text(&icon(&fx), TEMPLATES[0].2);
}

#[test]
fn a_newer_flea_takes_over_an_older_ones_cut_off_install() {
    let fx = Fixture::new(&["papercraft"]);
    put(&icon(&fx), OLD);
    fx.root.dir("state/flea");
    fs::write(
        fx.state().join(PENDING),
        format!("{PENDING_MARK}\n{}", line(ICON_FILE, OLD)),
    )
    .unwrap();
    // Cut off again: the second intent names new bytes, so the first one's file must be recorded by then.
    cut_off(&fx, Mode::Sync);
    assert!(fs::read_to_string(fx.record())
        .unwrap()
        .contains(&line(ICON_FILE, OLD)));
    fx.sync().unwrap();
    assert_finished(&fx);
}

#[test]
fn only_a_template_caught_mid_swap_is_written_again() {
    for (recorded, returns) in [(OLD, true), (TEMPLATES[0].2, false)] {
        let fx = upgrade();
        fs::remove_file(icon(&fx)).unwrap();
        fx.seed_record(&format!("{MARK}\n{}", line(ICON_FILE, recorded)));
        fs::write(
            fx.state().join(PENDING),
            format!("{PENDING_MARK}\n{}", line(ICON_FILE, TEMPLATES[0].2)),
        )
        .unwrap();
        fx.sync().unwrap();
        // A record that already holds the new hash means the write finished and the user deleted it.
        assert_eq!(icon(&fx).exists(), returns);
    }
}

#[test]
fn a_marker_flea_cannot_read_claims_no_file() {
    let fx = Fixture::new(&["papercraft"]);
    put(&icon(&fx), TEMPLATES[0].2);
    fx.root.dir("state/flea");
    let forged = format!("# someone else\n{}", line(ICON_FILE, TEMPLATES[0].2));
    fs::write(fx.state().join(PENDING), forged).unwrap();
    assert_eq!(fx.release().unwrap(), NO_RECORD);
    assert_text(&icon(&fx), TEMPLATES[0].2);
}

#[test]
fn a_settled_sync_never_waits_for_the_icon_lock() {
    let fx = Fixture::new(&["papercraft"]);
    fx.sync().unwrap();
    let held = lock_state(&fx.state(), Instant::now() + ICONS_DEFAULT_BUDGET).unwrap();
    let site = fx.site();
    let line = within("a settled sync under a held icon lock", move || {
        sync_if_needed(&site).unwrap()
    });
    assert_eq!(line, UP_TO_DATE);

    // An unfinished run is work, so that sync does wait and finishes it once the lock is free.
    fs::write(fx.state().join(PENDING), format!("{PENDING_MARK}\n")).unwrap();
    let site = fx.site();
    let (done, answer) = std::sync::mpsc::channel();
    let waiting = std::thread::spawn(move || done.send(sync_if_needed(&site)).unwrap());
    let early = answer.recv_timeout(std::time::Duration::from_millis(200));
    assert!(early.is_err(), "an unfinished sync must take the lock");
    drop(held);
    waiting.join().unwrap();
    assert!(answer.recv().unwrap().is_ok());
    assert_eq!(fx.calls(), 2);
    assert!(!fx.state().join(PENDING).exists());
}

#[test]
fn a_state_path_that_leaves_the_home_syncs_nothing() {
    let fx = Fixture::new(&["papercraft"]);
    let home = fx.root.dir("home");
    let outside = fx.root.dir("outside");
    symlink(&outside, home.join("linked")).unwrap();
    symlink(fx.root.join("absent"), home.join("dangling")).unwrap();
    for escape in [
        "../temporary-state/flea",
        "missing/../../temporary-state/flea",
        "linked/flea",
        "linked/deeper/flea",
        "dangling/flea",
    ] {
        let mut site = fx.site();
        site.state_dir = home.join(escape);
        assert_eq!(
            sync_in_home(&site, &home).unwrap(),
            FOREIGN_STATE,
            "{escape}"
        );
        assert!(!fx.user().exists(), "{escape}");
        assert!(!fx.root.join("temporary-state").exists(), "{escape}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{escape}");
    }
    assert!(!inside_home(&home, Path::new("relative/flea")));
}

#[test]
fn a_state_path_that_stays_in_the_home_still_syncs() {
    for inside in [
        ".local/state/flea",
        "real/../.local/state/flea",
        "linked/flea",
    ] {
        let fx = Fixture::new(&["papercraft"]);
        let home = fx.root.dir("home");
        symlink(fx.root.dir("home/real"), home.join("linked")).unwrap();
        // The home itself may be reached through a link.
        let alias = fx.root.join("home-alias");
        symlink(&home, &alias).unwrap();
        let mut site = fx.site();
        site.state_dir = alias.join(inside);
        assert_eq!(
            sync_in_home(&site, &home).unwrap(),
            "icons: installed 2 templates (papercraft)",
            "{inside}"
        );
    }
}
