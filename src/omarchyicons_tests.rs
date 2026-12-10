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
        claim_with(
            &self.program,
            &self.system(),
            || Ok(self.user()),
            || Ok(self.state()),
        )
    }

    fn release(&self) -> Result<String, String> {
        release_with(&self.program, &self.system(), &self.user(), &self.state())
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

    let missing = fx.root.join("missing-helper");
    assert_eq!(
        claim_with(
            &missing,
            &fx.system(),
            || panic!("unused"),
            || panic!("unused")
        )
        .unwrap(),
        SKIPPED
    );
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
    let (prog, sys, usr, st) = (
        fx_fifo.program.clone(),
        fx_fifo.system(),
        fx_fifo.user(),
        fx_fifo.state(),
    );
    let err = within("claim with FIFO template", move || {
        claim_with(&prog, &sys, || Ok(usr), || Ok(st)).unwrap_err()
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
fn all_embedded_templates_and_static_svgs_render_to_valid_svg() {
    let palette = [
        ("{{ icon_main }}", "#7aa2f7"),
        ("{{ icon_main_end }}", "#9ab8f9"),
        ("{{ icon_mark }}", "#bb9af7"),
        ("{{ icon_paper }}", "#c0caf5"),
        ("{{ icon_body }}", "#1a1b26"),
        ("{{ icon_edge }}", "#414868"),
        ("{{ icon_ink }}", "#565f89"),
        ("{{ icon_shadow }}", "#101119"),
        ("{{ icon_contrast }}", "#101119"),
        ("{{ icon_red }}", "#f7768e"),
        ("{{ icon_orange }}", "#ff9e64"),
    ];
    for (set, file, tpl) in TEMPLATES {
        assert!(
            tpl.contains("{{ icon_main }}"),
            "{set}/{file} must use icon_main"
        );
        let mut rendered = tpl.to_string();
        for (token, hex) in palette {
            rendered = rendered.replace(token, hex);
        }
        assert!(
            !rendered.contains("{{"),
            "{set}/{file} left unsubstituted token: {rendered}"
        );
        assert!(
            !rendered.contains("}}"),
            "{set}/{file} left stray braces: {rendered}"
        );
        assert_well_formed_svg(&format!("{set}/{file}"), &rendered);
    }
    assert_well_formed_svg(
        "static/flea.svg",
        include_str!("../packaging/com.thisisgm.flea.svg"),
    );
    assert_well_formed_svg(
        "static/flea-logo.svg",
        include_str!("../packaging/com.thisisgm.flea-logo.svg"),
    );
}

fn assert_well_formed_svg(label: &str, text: &str) {
    let trimmed = text.trim();
    assert!(
        trimmed.starts_with("<svg ") && trimmed.ends_with("</svg>"),
        "{label} missing svg root"
    );
    assert!(
        trimmed.contains("xmlns=\"http://www.w3.org/2000/svg\""),
        "{label} missing xmlns"
    );
    assert!(trimmed.contains("viewBox=\""), "{label} missing viewBox");
    let mut stack: Vec<String> = Vec::new();
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if trimmed[i..].starts_with("<!--") {
            let end = trimmed[i + 4..].find("-->").expect("closed xml comment");
            i += 4 + end + 3;
            continue;
        }
        let end = trimmed[i..].find('>').expect("closed xml tag");
        let inner = trimmed[i + 1..i + end].trim();
        if let Some(closing) = inner.strip_prefix('/') {
            let open = stack.pop().expect("matching open tag");
            assert_eq!(open, closing.trim(), "{label} mismatched closing tag");
        } else if !inner.ends_with('/') {
            let tag = inner.split_whitespace().next().expect("tag name");
            stack.push(tag.to_string());
        }
        i += end + 1;
    }
    assert!(stack.is_empty(), "{label} unclosed tags: {stack:?}");
}

#[path = "omarchyicons_hardening_tests.rs"]
mod hardening;

pub(super) use hardening::run_before_apply;
