use super::*;
use std::cell::RefCell;
use std::io::Cursor;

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
