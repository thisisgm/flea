use super::templates::template_hash;
use super::*;
use crate::backend::fifotest::{mkfifo, within};
use crate::backend::testdir::TestDir;
use sha2::{Digest, Sha256};
use std::os::unix::fs::symlink;

const FAKE_HELPER: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
printf '%s\n' "${OMARCHY_PATH-}" >> "$root/calls"
test ! -e "$root/fail-helper" || exit 27
"#;

struct Fixture {
    root: TestDir,
    program: PathBuf,
}

impl Fixture {
    fn new(sets: &[&str]) -> Self {
        let root = TestDir::new("omarchy-icons");
        root.dir("system/icons");
        for set in sets {
            root.dir(&format!("system/icons/{set}"));
        }
        root.file("calls", "");
        let program = root.script("omarchy-theme-set-icons", FAKE_HELPER);
        Self { root, program }
    }

    fn site(&self) -> Site {
        Site {
            program: self.program.clone(),
            omarchy_root: self.system(),
            user_root: self.user(),
            state_dir: self.state(),
            set_name: self.root.join("icons.name"),
        }
    }

    fn system(&self) -> PathBuf {
        self.root.join("system")
    }

    fn user(&self) -> PathBuf {
        self.root.join("home/.config/omarchy/icons")
    }

    fn state(&self) -> PathBuf {
        self.root.join("state/flea")
    }

    fn record(&self) -> PathBuf {
        self.state().join(RECORD)
    }

    fn claim(&self) -> Result<String, String> {
        claim_with(&self.site(), Mode::Explicit)
    }

    fn sync(&self) -> Result<String, String> {
        sync_if_needed(&self.site())
    }

    fn release(&self) -> Result<String, String> {
        release_with(&self.site())
    }

    fn opt_out(&self) -> PathBuf {
        self.state().join(OPT_OUT)
    }

    fn calls(&self) -> usize {
        fs::read_to_string(self.root.join("calls"))
            .unwrap()
            .lines()
            .count()
    }

    fn seed_record(&self, text: &str) {
        self.root.dir("state/flea");
        self.root.file("state/flea/default-icons.txt", text);
    }
}

#[test]
fn claim_repeat_and_release_install_all_four_templates_and_clean_up() {
    let fx = Fixture::new(&["papercraft", "arcade"]);
    let calls = fx.root.join("calls");
    let root_line = format!("{}\n", fx.system().display());
    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 4 templates (papercraft, arcade)"
    );
    assert_eq!(fs::read_to_string(&calls).unwrap(), root_line);
    let record_text = fs::read_to_string(fx.record()).unwrap();
    assert!(record_text.starts_with(&format!("{MARK}\n")));
    for (set, file, body) in TEMPLATES {
        let path = fx.user().join(set).join(file);
        assert_eq!(fs::read_to_string(&path).unwrap(), body);
        let expected_line = format!("{set}/{file} {:x}", Sha256::digest(body.as_bytes()));
        assert!(
            record_text.lines().any(|line| line == expected_line),
            "{record_text}"
        );
    }

    let before = fs::metadata(fx.record()).unwrap().modified().unwrap();
    assert_eq!(fx.claim().unwrap(), ALREADY_INSTALLED);
    assert_eq!(fx.calls(), 1);
    assert_eq!(
        fs::metadata(fx.record()).unwrap().modified().unwrap(),
        before
    );

    assert_eq!(fx.release().unwrap(), "icons: removed 4 templates");
    assert_eq!(fs::read_to_string(&calls).unwrap(), root_line.repeat(2));
    assert!(!fx.record().exists());
    assert!(!fx.user().exists());
    assert_eq!(fx.release().unwrap(), NO_RECORD);
    assert_eq!(fx.calls(), 2);
}

#[test]
fn skips_absent_sets_and_never_creates_phantom_set_directories() {
    let fx = Fixture::new(&["papercraft"]);
    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 2 templates (papercraft)"
    );
    assert!(fx.user().join("papercraft").join(ICON_FILE).is_file());
    assert!(fx.user().join("papercraft").join(LOGO_FILE).is_file());
    assert!(!fx.user().join("arcade").exists());

    let empty = Fixture::new(&[]);
    assert_eq!(empty.claim().unwrap(), NO_SETS);
    assert_eq!(empty.calls(), 0);
    assert!(!empty.user().exists());
    assert!(!empty.state().exists());

    let mut absent = Fixture::new(&["papercraft"]);
    absent.program = absent.root.join("missing-helper");
    assert_eq!(absent.claim().unwrap(), SKIPPED);
    assert!(!absent.user().exists());
    assert!(!absent.state().exists());
}

#[test]
fn repeat_claim_retains_ownership_of_templates_from_a_missing_set() {
    let fx = Fixture::new(&["papercraft", "arcade"]);
    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 4 templates (papercraft, arcade)"
    );
    let before = fs::read(fx.record()).unwrap();
    fs::remove_dir(fx.system().join("icons/arcade")).unwrap();

    assert_eq!(fx.claim().unwrap(), ALREADY_INSTALLED);
    assert_eq!(fs::read(fx.record()).unwrap(), before);

    let missing = fx.user().join("papercraft").join(ICON_FILE);
    fs::remove_file(&missing).unwrap();
    fx.root.file("fail-helper", "");
    assert!(fx.claim().unwrap_err().contains("exit status: 27"));
    assert!(!missing.exists());
    assert_eq!(fs::read(fx.record()).unwrap(), before);

    fs::remove_file(fx.root.join("fail-helper")).unwrap();
    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 4 templates (papercraft, arcade)"
    );
    assert_eq!(fs::read(fx.record()).unwrap(), before);
    assert_eq!(fx.release().unwrap(), "icons: removed 4 templates");
    assert!(!fx.user().exists());
    assert!(!fx.record().exists());
}

#[test]
fn preserves_user_modified_templates_on_both_claim_and_release() {
    let fx = Fixture::new(&["papercraft", "arcade"]);
    let custom = "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- user --></svg>\n";
    fs::create_dir_all(fx.user().join("papercraft")).unwrap();
    let custom_path = fx.user().join("papercraft").join(ICON_FILE);
    fs::write(&custom_path, custom).unwrap();

    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 3 templates (papercraft, arcade), left 1 user template alone"
    );
    assert_eq!(fs::read_to_string(&custom_path).unwrap(), custom);
    assert!(!fs::read_to_string(fx.record())
        .unwrap()
        .contains("papercraft/com.thisisgm.flea.svg.tpl "));

    let edited_after_claim = fx.user().join("arcade").join(LOGO_FILE);
    let user_edit = "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- edited --></svg>\n";
    fs::write(&edited_after_claim, user_edit).unwrap();
    fs::remove_dir(fx.system().join("icons/arcade")).unwrap();

    assert!(fx.claim().unwrap().contains("left 1 user template alone"));
    assert_eq!(
        fx.release().unwrap(),
        "icons: removed 2 templates, left 1 user-modified template alone"
    );
    assert_eq!(fs::read_to_string(&custom_path).unwrap(), custom);
    assert_eq!(fs::read_to_string(&edited_after_claim).unwrap(), user_edit);
    assert!(!fx.user().join("papercraft").join(LOGO_FILE).exists());
    assert!(!fx.user().join("arcade").join(ICON_FILE).exists());
    assert!(!fx.record().exists());
}

#[test]
fn rollback_on_helper_failure_restores_clean_and_upgraded_states() {
    let fx = Fixture::new(&["papercraft", "arcade"]);
    fx.root.file("fail-helper", "");
    assert!(fx.claim().unwrap_err().contains("exit status: 27"));
    assert!(!fx.user().exists());
    assert!(!fx.record().exists());

    fs::remove_file(fx.root.join("fail-helper")).unwrap();
    let old_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><!-- old flea --></svg>\n";
    fs::create_dir_all(fx.user().join("papercraft")).unwrap();
    let target = fx.user().join("papercraft").join(ICON_FILE);
    fs::write(&target, old_svg).unwrap();
    let old_hash = "f4b5fbde5e602e30a5f016416eda720ec82760ce380ddcdaddbf9bd1cb8c16b8";
    let old_rec = format!("{MARK}\npapercraft/{ICON_FILE} {old_hash}\n");
    fx.seed_record(&old_rec);

    fx.root.file("fail-helper", "");
    assert!(fx.claim().unwrap_err().contains("exit status: 27"));
    assert_eq!(fs::read_to_string(&target).unwrap(), old_svg);
    assert_eq!(fs::read_to_string(fx.record()).unwrap(), old_rec);
    assert!(!fx.user().join("arcade").exists());

    fs::remove_file(fx.root.join("fail-helper")).unwrap();
    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 4 templates (papercraft, arcade)"
    );

    fx.root.file("fail-helper", "");
    assert!(fx.release().unwrap_err().contains("exit status: 27"));
    assert!(fx.record().is_file());
    for (set, file, body) in TEMPLATES {
        assert_eq!(
            fs::read_to_string(fx.user().join(set).join(file)).unwrap(),
            body
        );
    }
}

#[test]
fn refuses_symlink_fifo_and_directory_traps_without_writes() {
    let fx_link = Fixture::new(&["papercraft"]);
    fs::create_dir_all(fx_link.user().join("papercraft")).unwrap();
    let victim = fx_link.root.file("victim.txt", "keep");
    symlink(&victim, fx_link.user().join("papercraft").join(ICON_FILE)).unwrap();
    assert!(fx_link.claim().unwrap_err().contains("not a regular file"));
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
    assert_eq!(fx_link.calls(), 0);

    let fx_dir = Fixture::new(&["papercraft"]);
    fs::create_dir_all(fx_dir.user().join("papercraft").join(ICON_FILE)).unwrap();
    assert!(fx_dir.claim().unwrap_err().contains("not a regular file"));
    assert_eq!(fx_dir.calls(), 0);

    let fx_dir_link = Fixture::new(&["papercraft"]);
    fs::create_dir_all(fx_dir_link.user().parent().unwrap()).unwrap();
    symlink(fx_dir_link.root.dir("outside"), fx_dir_link.user()).unwrap();
    assert!(fx_dir_link.claim().unwrap_err().contains("not a directory"));
    assert_eq!(fx_dir_link.calls(), 0);

    let fx_fifo = Fixture::new(&["papercraft"]);
    fs::create_dir_all(fx_fifo.user().join("papercraft")).unwrap();
    let fifo = fx_fifo.user().join("papercraft").join(ICON_FILE);
    mkfifo(&fifo);
    let site = fx_fifo.site();
    let err = within("claim with FIFO template", move || {
        claim_with(&site, Mode::Explicit).unwrap_err()
    });
    assert!(err.contains("not a regular file"));
    assert_eq!(fx_fifo.calls(), 0);

    let fx_state_fifo = Fixture::new(&["papercraft"]);
    fx_state_fifo.root.dir("state");
    mkfifo(&fx_state_fifo.state());
    let err = within("release with FIFO state dir", move || {
        fx_state_fifo.release().unwrap_err()
    });
    assert!(err.contains("could not be locked"));
}

#[test]
fn refuses_foreign_or_corrupt_undo_records_without_side_effects() {
    for bad in [
        "papercraft/com.thisisgm.flea.svg.tpl aaaa\n".to_string(),
        format!("{MARK}\n"),
        format!(
            "{MARK}\n../escape/com.thisisgm.flea.svg.tpl {}\n",
            "a".repeat(64)
        ),
        format!("{MARK}\npapercraft/other.svg.tpl {}\n", "a".repeat(64)),
        format!("{MARK}\npapercraft/{ICON_FILE} not-a-sha\n"),
    ] {
        let fx = Fixture::new(&["papercraft"]);
        fx.seed_record(&bad);
        assert!(fx.claim().is_err(), "{bad}");
        assert!(fx.release().is_err(), "{bad}");
        assert_eq!(fx.calls(), 0);
        assert_eq!(fs::read_to_string(fx.record()).unwrap(), bad);
    }
}

#[test]
fn short_deadline_refuses_writes_and_slow_redraw_kills_helper_and_rolls_back() {
    use std::time::Duration;

    let mut fx = Fixture::new(&["papercraft"]);
    let short = Instant::now() + Duration::from_millis(500);
    let err = claim_with_before(&fx.site(), Mode::Explicit, short).unwrap_err();
    assert!(err.contains("too little time remained"), "{err}");
    assert!(!fx.user().exists());
    assert!(!fx.record().exists());

    let pid_file = fx.root.join("helper.pid");
    fx.program = fx.root.script(
        "slow-icons",
        &format!(
            "#!/bin/sh\nsleep 30 >/dev/null 2>&1 & echo $! > '{}'\nwait\n",
            pid_file.display()
        ),
    );
    let dl = Instant::now() + Duration::from_millis(1800);
    let err = claim_with_before(&fx.site(), Mode::Explicit, dl).unwrap_err();
    assert!(err.contains("timed out"), "{err}");
    assert!(!fx.user().exists(), "templates must roll back on slow redraw");
    assert!(!fx.record().exists());
    assert!(!fx.state().join(PENDING).exists());
    let pid = fs::read_to_string(&pid_file).unwrap();
    let proc_path = Path::new("/proc").join(pid.trim());
    let wait = Instant::now();
    while proc_path.exists() && wait.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!proc_path.exists(), "slow icon helper descendant survived kill");
}

#[test]
fn held_state_lock_fails_within_deadline_for_release_and_optional_opt_out() {
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::Duration;

    let mut fx = Fixture::new(&["papercraft"]);
    fx.root.dir("state/flea");
    let held = fs::File::options()
        .custom_flags(crate::oflags::O_DIRECTORY)
        .read(true)
        .open(fx.state())
        .unwrap();
    held.lock().unwrap();

    let start = Instant::now();
    let dl = start + Duration::from_millis(120);
    let err = release_with_before(&fx.site(), dl).unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    assert!(err.contains("could not be locked") && err.contains("state lock"), "{err}");
    assert!(!fx.opt_out().exists(), "must not mutate state without lock");

    // Optional lock path when helper is missing and opt-out file exists is also deadline-bounded.
    fx.root.file(&format!("state/flea/{OPT_OUT}"), OPT_OUT_TEXT);
    fx.program = fx.root.join("missing-helper");
    let start2 = Instant::now();
    let err2 = claim_with_before(&fx.site(), Mode::Explicit, start2 + Duration::from_millis(120)).unwrap_err();
    assert!(start2.elapsed() < Duration::from_secs(1), "{:?}", start2.elapsed());
    assert!(err2.contains("could not be locked") && err2.contains("state lock"), "{err2}");
    assert!(fx.opt_out().exists(), "opt-out must stay intact without lock");
    drop(held);
}

#[path = "omarchyicons_hardening_tests.rs"]
mod hardening;
#[path = "omarchyicons_recovery_tests.rs"]
mod recovery;
#[path = "omarchyicons_svg_tests.rs"]
mod svg;
#[path = "omarchyicons_sync_tests.rs"]
mod sync;

pub(super) use hardening::run_before_apply;
pub(super) use recovery::run_after_writes;
