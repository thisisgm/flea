use super::templates::{inspect_regular_hash, TemplateHash};
use super::*;
use std::cell::RefCell;
use std::io::Cursor;
use std::process::Command;

thread_local! {
    static BEFORE_APPLY: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

pub(in super::super) fn run_before_apply() {
    if let Some(edit) = BEFORE_APPLY.with_borrow_mut(Option::take) {
        edit();
    }
}

fn save_before_apply(path: &Path) {
    let path = path.to_path_buf();
    BEFORE_APPLY.with_borrow_mut(|slot| {
        assert!(slot
            .replace(Box::new(move || fs::write(path, "user edit").unwrap()))
            .is_none());
    });
}

fn seed_owned(fx: &Fixture, content: &str) -> PathBuf {
    fx.root.dir("home/.config/omarchy/icons/papercraft");
    let path = fx.root.file(
        &format!("home/.config/omarchy/icons/papercraft/{ICON_FILE}"),
        content,
    );
    fx.seed_record(&format!(
        "{MARK}\npapercraft/{ICON_FILE} {}\n",
        template_hash(content.as_bytes())
    ));
    path
}

#[test]
fn claim_preserves_an_owned_template_edited_after_planning() {
    let fx = Fixture::new(&["papercraft"]);
    let path = seed_owned(&fx, "old template");
    save_before_apply(&path);

    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 1 template (papercraft), left 1 user template alone"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "user edit");
    assert!(!fs::read_to_string(fx.record())
        .unwrap()
        .contains(&format!("/{ICON_FILE} ")));
}

#[test]
fn claim_preserves_a_template_created_after_planning() {
    let fx = Fixture::new(&["papercraft"]);
    let path = fx
        .root
        .dir("home/.config/omarchy/icons/papercraft")
        .join(ICON_FILE);
    save_before_apply(&path);

    assert_eq!(
        fx.claim().unwrap(),
        "icons: installed 1 template (papercraft), left 1 user template alone"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "user edit");
}

#[test]
fn undo_preserves_an_owned_template_edited_after_planning() {
    let fx = Fixture::new(&["papercraft"]);
    let path = seed_owned(&fx, "old template");
    save_before_apply(&path);

    assert_eq!(
        fx.release().unwrap(),
        "icons: left 1 user-modified template alone"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "user edit");
    assert!(!fx.record().exists());
    assert_eq!(fx.calls(), 0);
}

#[test]
fn claim_rollback_preserves_edits_to_updated_and_created_templates() {
    let mut fx = Fixture::new(&["papercraft", "arcade"]);
    let path = seed_owned(&fx, "old template");
    let created = fx.user().join("papercraft").join(LOGO_FILE);
    let record = fs::read(fx.record()).unwrap();
    fx.program = fx.root.script("edit-and-fail", &format!(
        "#!/bin/sh\nset -eu\ncd \"${{0%/*}}/home/.config/omarchy/icons/papercraft\"\n\
         printf 'updated by user' > '{ICON_FILE}'\nprintf 'created by user' > '{LOGO_FILE}'\nexit 27\n"
    ));

    let err = fx.claim().unwrap_err();
    assert!(err.ends_with("(exit status: 27)"), "{err}");
    assert_eq!(fs::read_to_string(path).unwrap(), "updated by user");
    assert_eq!(fs::read_to_string(created).unwrap(), "created by user");
    assert!(!fx.user().join("arcade").exists());
    assert_eq!(fs::read(fx.record()).unwrap(), record);
}

#[test]
fn undo_rollback_preserves_a_template_recreated_by_the_helper() {
    let mut fx = Fixture::new(&["papercraft"]);
    let path = seed_owned(&fx, "old template");
    let record = fs::read(fx.record()).unwrap();
    fx.program = fx.root.script(
        "create-and-fail",
        &format!(
            "#!/bin/sh\nset -eu\ncd \"${{0%/*}}\"\n\
         mkdir -p home/.config/omarchy/icons/papercraft\n\
         printf 'user edit' > 'home/.config/omarchy/icons/papercraft/{ICON_FILE}'\nexit 27\n"
        ),
    );

    let err = fx.release().unwrap_err();
    assert!(err.ends_with("(exit status: 27)"), "{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "user edit");
    assert_eq!(fs::read(fx.record()).unwrap(), record);
}

#[test]
fn oversized_template_is_untouched_on_claim_and_undo() {
    let fx = Fixture::new(&["papercraft"]);
    let bytes = "x".repeat(FILE_MAX as usize + 1);
    let path = seed_owned(&fx, &bytes);
    let record = fs::read(fx.record()).unwrap();

    assert!(matches!(
        inspect_regular_hash(&path).unwrap(),
        TemplateHash::Custom
    ));
    assert!(fx.claim().unwrap().contains("left 1 user template alone"));
    assert_eq!(fs::read_to_string(&path).unwrap(), bytes);
    fs::write(fx.record(), record).unwrap();

    assert_eq!(
        fx.release().unwrap(),
        "icons: left 1 user-modified template alone"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), bytes);
    assert!(!fx.record().exists());
}

#[test]
fn template_read_stops_at_one_byte_past_the_limit() {
    for len in [FILE_MAX, FILE_MAX * 2] {
        let mut reader = Cursor::new(vec![b'x'; len as usize]);
        let read = templates::read_capped(&mut reader).unwrap();
        assert_eq!(reader.position(), len.min(FILE_MAX + 1));
        assert_eq!(
            read.map(|bytes| bytes.len()),
            (len == FILE_MAX).then_some(len as usize)
        );
    }
}

#[test]
fn claim_and_undo_refuse_a_symlinked_state_directory() {
    let fx = Fixture::new(&["papercraft"]);
    let outside = fx.root.dir("outside");
    fx.root.dir("state");
    symlink(&outside, fx.state()).unwrap();
    let record = outside.join(RECORD);

    assert!(fx.claim().unwrap_err().contains("could not be locked"));
    assert!(!record.exists());
    assert!(!fx.user().exists());
    let original = format!(
        "{MARK}\npapercraft/{ICON_FILE} {}\n",
        template_hash(b"old template")
    );
    fs::write(&record, &original).unwrap();

    assert!(fx.release().unwrap_err().contains("could not be locked"));
    assert_eq!(fs::read_to_string(&record).unwrap(), original);
    assert_eq!(fx.calls(), 0);
}

#[test]
fn record_errors_name_the_state_record() {
    let fx = Fixture::new(&["papercraft"]);
    let record = fx.root.dir("state/flea").join(RECORD);
    fs::write(&record, [0xff]).unwrap();
    let error = fx.release().unwrap_err();
    assert!(
        error.contains(&format!("{} could not be read", record.display())),
        "{error}"
    );
    assert!(!error.contains("/proc/self/fd"), "{error}");
    fs::remove_file(&record).unwrap();

    let obstructed = record.clone();
    BEFORE_APPLY.with_borrow_mut(|slot| {
        assert!(slot
            .replace(Box::new(move || fs::create_dir(obstructed).unwrap()))
            .is_none());
    });
    let error = fx.claim().unwrap_err();
    for action in ["written", "removed"] {
        assert!(
            error.contains(&format!("{} could not be {action}", record.display())),
            "{error}"
        );
    }
    assert!(!error.contains("/proc/self/fd"), "{error}");
    assert!(!fx.user().exists());
    assert_eq!(fx.calls(), 0);
}

#[test]
fn claim_and_undo_follow_a_symlinked_xdg_state_home() {
    const CHILD: &str = "FLEA_TEST_SYMLINKED_STATE_HOME";
    if std::env::var_os(CHILD).is_some() {
        let root = std::env::current_dir().unwrap();
        assert!(crate::backend::testdir::removable(&root));
        let record = root.join("state-target/flea").join(RECORD);
        assert_eq!(
            claim().unwrap(),
            "icons: installed 2 templates (papercraft)"
        );
        assert!(record.is_file());
        assert_eq!(release().unwrap(), "icons: removed 2 templates");
        assert!(!record.exists());
        return;
    }

    let fx = Fixture::new(&["papercraft"]);
    let state_home = fx.root.join("state");
    symlink(fx.root.dir("state-target"), &state_home).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "defaults::omarchyicons::tests::hardening::claim_and_undo_follow_a_symlinked_xdg_state_home",
        ])
        .current_dir(fx.root.path())
        .env(CHILD, "1")
        .env("HOME", fx.root.dir("home"))
        .env("XDG_STATE_HOME", &state_home)
        .env("OMARCHY_PATH", fx.system())
        .env("PATH", fx.root.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(state_home.is_symlink());
    assert_eq!(fx.calls(), 2);
}

#[test]
fn helper_receives_omarchy_path() {
    const EXPECTED: &str = "FLEA_TEST_HELPER_OMARCHY_PATH";
    if std::env::var_os(EXPECTED).is_some() {
        let dir = TestDir::new("omarchy-helper-env");
        let helper = dir.script(
            HELPER,
            "#!/bin/sh\nset -eu\n[ \"$OMARCHY_PATH\" = \"$FLEA_TEST_HELPER_OMARCHY_PATH\" ]\n",
        );
        assert_eq!(run_helper(&helper, &omarchy_root()).unwrap(), Some(()));
        return;
    }

    for configured in [None, Some(""), Some("/custom/omarchy")] {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args([
            "--exact",
            "defaults::omarchyicons::tests::hardening::helper_receives_omarchy_path",
        ]);
        if let Some(path) = configured {
            child.env("OMARCHY_PATH", path);
        } else {
            child.env_remove("OMARCHY_PATH");
        }
        child.env(
            EXPECTED,
            configured
                .filter(|p| !p.is_empty())
                .unwrap_or("/usr/share/omarchy"),
        );
        let output = child.output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("test result: ok. 1 passed;"),
            "{configured:?}: {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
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
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "{:?}",
        start.elapsed()
    );
    assert!(
        err.contains("could not be locked") && err.contains("state lock"),
        "{err}"
    );
    assert!(!fx.opt_out().exists(), "must not mutate state without lock");

    // Optional lock path when helper is missing and opt-out file exists is also deadline-bounded.
    fx.root.file(&format!("state/flea/{OPT_OUT}"), OPT_OUT_TEXT);
    fx.program = fx.root.join("missing-helper");
    let start2 = Instant::now();
    let err2 = claim_with_before(
        &fx.site(),
        Mode::Explicit,
        start2 + Duration::from_millis(120),
    )
    .unwrap_err();
    assert!(
        start2.elapsed() < Duration::from_secs(1),
        "{:?}",
        start2.elapsed()
    );
    assert!(
        err2.contains("could not be locked") && err2.contains("state lock"),
        "{err2}"
    );
    assert!(
        fx.opt_out().exists(),
        "opt-out must stay intact without lock"
    );
    drop(held);
}
