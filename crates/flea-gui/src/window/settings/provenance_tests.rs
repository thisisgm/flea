use super::*;
use flea::ui_logic_settings_pages::{
    about,
    rows::{Kind, Row},
    update, Text,
};
use flea::update_local::workdir::{make_tree, WorkDir};
use std::{fs, os::unix::fs::symlink};

// The About rows for a build whose owner query answered owner, with the updater's answer for an unowned build.
fn drawn(owner: &str) -> Vec<Row> {
    let mut facts = about::Facts {
        version: "0.4.0".into(),
        handler: "kitty-open.desktop".into(),
        update: update::answered(&update::idle(), "unchecked unowned - -\n", 0),
        ..about::Facts::default()
    };
    apply(&mut facts, owner, &about::PackageFacts::default());
    about::rows(&facts, true, "English", Vec::new())
}

fn row<'a>(rows: &'a [Row], label: &'static str) -> &'a Row {
    rows.iter()
        .find(|row| row.label == Text::Key(label))
        .expect(label)
}

#[test]
fn settings_about_unowned_build_names_its_source_and_package() {
    let rows = drawn("");
    assert_eq!(
        row(&rows, "settings.about.installed_from").value,
        Text::Key("settings.about.source_unowned")
    );
    assert_eq!(
        row(&rows, "settings.about.package").value,
        Text::Key("settings.about.not_owned")
    );
}

#[test]
fn settings_about_owned_build_with_failed_query_names_source_and_unknown_package() {
    let rows = drawn("flea-bin");
    assert_eq!(
        row(&rows, "settings.about.installed_from").value,
        Text::Key("settings.about.source_local")
    );
    assert_eq!(
        row(&rows, "settings.about.package").value,
        Text::Key("settings.about.not_reported")
    );
}

#[test]
fn settings_about_unowned_update_row_reads_built_from_source() {
    let rows = drawn("");
    let flea = row(&rows, "settings.about.update_flea");
    assert_eq!(flea.value, Text::Key("settings.update.source"));
    assert_eq!(flea.kind, Kind::Fact);
    assert!(flea.inert);
    assert_eq!(row(&rows, "settings.update.note_source").kind, Kind::Hint);
}

#[test]
fn settings_about_check_automatically_is_ticked_when_unset() {
    let rows = about::rows(
        &about::Facts::default(),
        about::auto_check(None),
        "English",
        Vec::new(),
    );
    assert!(row(&rows, "settings.about.check_automatically").on);
}

// The About panel and updater before and after claim.rs's owner step, seeded in one update so the window's own pacman probe cannot decide.
type Drawn = (Vec<Row>, update::Status);

fn probed(owner: &str, answer: &str, cx: &mut gpui::TestAppContext) -> (Drawn, Drawn) {
    let status = update::Status {
        kind: "opr".to_owned(),
        ..update::idle()
    };
    probed_with_update(
        (owner.into(), about::package_facts(answer), false),
        status,
        true,
        cx,
    )
}

fn probed_with_update(
    (owner, package, standalone): (String, about::PackageFacts, bool),
    status: update::Status,
    automatic: bool,
    cx: &mut gpui::TestAppContext,
) -> (Drawn, Drawn) {
    let (backend, _requests) = crate::backend::Backend::test_channel();
    let (entity, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = if automatic {
            flea::uischema::defaults()
        } else {
            flea::jsondoc::parse(r#"{"updates":{"autoCheck":false}}"#).unwrap()
        };
        shell.open_settings(window, cx);
        shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .update(cx, |view, _| view.panel.show_section("about"));
        shell
    });
    entity.update(&mut cx, |shell, cx| {
        shell.settings.update = status;
        shell.sync_settings_update(cx);
        let panel = shell.settings.panel.clone().unwrap();
        panel.update(cx, |view, _| {
            let blank = about::Facts::default();
            view.panel.facts.about.source = blank.source;
            view.panel.facts.about.package = blank.package;
            view.panel.facts.about.built = blank.built;
            view.panel.rebuild();
        });
        let read = |shell: &crate::state::Shell, cx: &mut gpui::Context<crate::state::Shell>| {
            (
                panel.read(cx).panel.rows.clone(),
                shell.settings.update.clone(),
            )
        };
        let before = read(shell, cx);
        shell.settings_owner(&owner, &package, standalone, cx);
        (before, read(shell, cx))
    })
}

#[gpui::test]
fn settings_about_reopening_preserves_standalone_update_actions(cx: &mut gpui::TestAppContext) {
    let checked = update::answered(&update::idle(), "available standalone 0.4.3 0.4.4", 1);
    for (standalone, status, action) in [
        (true, update::idle(), "check"),
        (true, checked.clone(), "launch"),
        (false, checked, "launch"),
    ] {
        let facts = (String::new(), about::PackageFacts::default(), standalone);
        let (before, (rows, after)) = probed_with_update(facts, status, true, cx);
        assert_eq!(after, before.1);
        assert_eq!(update::on_activate(&after), action);
        let flea = row(&rows, "settings.about.update_flea");
        assert_eq!(flea.kind, Kind::Action);
        assert!(!flea.inert);
    }
}

const PATH_PROBE_CHILD: &str =
    "window::settings::provenance::tests::settings_about_standalone_path_probe_child";
const PATH_PROBE_ENV: &str = "FLEA_TEST_ABOUT_PATH_PROBE";

#[test]
fn settings_about_direct_standalone_launch_keeps_manual_check() {
    const PRIVATE: u32 = 0o700;
    let fixture = WorkDir::new(Path::new("/tmp")).unwrap();
    let root = fixture.path();
    let version = root.join("install/versions/0.4.4");
    make_tree(&version.join("bin"), PRIVATE).unwrap();
    make_tree(&root.join("bin"), PRIVATE).unwrap();
    let launcher = version.join("bin/flea");
    flea::executable_file::write(&launcher, b"#!/bin/sh\nexit 0\n", PRIVATE).unwrap();
    fs::write(version.join(flea::update_local::META), "sha256=fixture\n").unwrap();
    symlink("versions/0.4.4", root.join("install/current")).unwrap();
    symlink("../install/current/bin/flea", root.join("bin/flea")).unwrap();
    fs::write(root.join("flea"), "nonexecutable first PATH match\n").unwrap();
    flea::executable_file::write(&root.join("bin/pacman"), b"#!/bin/sh\nexit 1\n", PRIVATE)
        .unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", PATH_PROBE_CHILD, "--nocapture"])
        .env_clear()
        .env("HOME", root)
        .env("PATH", ":bin")
        .env(PATH_PROBE_ENV, "1")
        .current_dir(root)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("manual standalone check is active"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[gpui::test]
fn settings_about_standalone_path_probe_child(cx: &mut gpui::TestAppContext) {
    if std::env::var_os(PATH_PROBE_ENV).is_none() {
        return;
    }
    assert_eq!(
        crate::window::startup::binary().as_path(),
        Path::new("flea")
    );
    assert!(Command::new("flea").status().unwrap().success());
    let facts = probe();
    assert!(facts.0.is_empty());
    assert!(facts.2);
    let (_, (rows, status)) = probed_with_update(facts, update::idle(), false, cx);
    assert_eq!(status, update::idle());
    assert!(!row(&rows, "settings.about.check_automatically").on);
    let flea = row(&rows, "settings.about.update_flea");
    assert_eq!(flea.kind, Kind::Action);
    assert!(!flea.inert);
    assert_eq!(update::on_activate(&status), "check");
    println!("manual standalone check is active");
}

#[gpui::test]
fn settings_about_an_unowned_probe_redraws_the_open_panel(cx: &mut gpui::TestAppContext) {
    let (_, (rows, status)) = probed("", "", cx);
    assert_eq!(status.state, update::State::Unchecked);
    assert_eq!(status.kind, "unowned");
    assert_eq!(
        row(&rows, "settings.about.installed_from").value,
        Text::Key("settings.about.source_unowned")
    );
    assert_eq!(
        row(&rows, "settings.about.package").value,
        Text::Key("settings.about.not_owned")
    );
    assert_eq!(
        row(&rows, "settings.about.update_flea").value,
        Text::Key("settings.update.source")
    );
}

#[gpui::test]
fn settings_about_an_owned_probe_redraws_the_open_panel(cx: &mut gpui::TestAppContext) {
    let (before, after) = probed("flea", super::package_tests::OPR_INFO, cx);
    assert_eq!(
        after.1, before.1,
        "an owned build keeps the updater's own answer"
    );
    assert_eq!(
        row(&after.0, "settings.about.installed_from").value,
        Text::Key("settings.about.source_opr")
    );
    assert_eq!(
        row(&after.0, "settings.about.package").value,
        Text::data("flea 0.3.2-1")
    );
}

#[gpui::test]
fn settings_about_a_local_probe_redraws_the_open_panel(cx: &mut gpui::TestAppContext) {
    let (before, after) = probed("flea", super::package_tests::LOCAL_INFO, cx);
    assert_eq!(
        after.1, before.1,
        "a local package keeps the updater's own answer"
    );
    assert_eq!(
        row(&after.0, "settings.about.installed_from").value,
        Text::Key("settings.about.source_local")
    );
    assert_eq!(
        row(&after.0, "settings.about.package").value,
        Text::data("flea 0.3.3-1")
    );
}

#[gpui::test]
fn settings_about_a_failed_package_probe_keeps_unknown_rows(cx: &mut gpui::TestAppContext) {
    let (before, after) = probed("flea", "", cx);
    assert_eq!(after.1, before.1);
    assert_eq!(
        row(&after.0, "settings.about.installed_from").value,
        Text::Key("settings.about.source_local")
    );
    assert_eq!(
        row(&after.0, "settings.about.package").value,
        Text::Key("settings.about.not_reported")
    );
    assert_eq!(
        row(&after.0, "settings.about.built").value,
        Text::Key("settings.about.not_recorded")
    );
}

const PACMAN_BOUND_CHILD: &str =
    "window::settings::provenance::tests::isolated_hung_pacman_is_bounded_and_reaped";
const PACMAN_BOUND_ENV: &str = "FLEA_TEST_PROVENANCE_BOUND_ROOT";

#[test]
fn settings_about_hung_pacman_is_bounded_and_reaped() {
    let fixture = WorkDir::new(Path::new("/tmp")).unwrap();
    let root = fixture.path();
    make_tree(&root.join("bin"), 0o700).unwrap();
    flea::executable_file::write(&root.join("bin/flea"), b"#!/bin/sh\nexit 0\n", 0o700).unwrap();
    for mode in ["hang-qqo", "hang-qi"] {
        let pid_file = root.join(format!("{mode}.pid"));
        let tmp_pid = root.join(format!("{mode}.pid.tmp"));
        let script = if mode == "hang-qqo" {
            format!(
                "#!/bin/sh\n/bin/sleep 30 >/dev/null 2>&1 & p=$!\nprintf '%s\\n' \"$p\" > '{}' && /bin/mv '{}' '{}'\nwait\n",
                tmp_pid.display(),
                tmp_pid.display(),
                pid_file.display()
            )
        } else {
            format!(
                "#!/bin/sh\nif [ \"$1\" = -Qqo ]; then printf 'flea\\n'; exit 0; fi\n/bin/sleep 30 >/dev/null 2>&1 & p=$!\nprintf '%s\\n' \"$p\" > '{}' && /bin/mv '{}' '{}'\nwait\n",
                tmp_pid.display(),
                tmp_pid.display(),
                pid_file.display()
            )
        };
        flea::executable_file::write(&root.join("bin/pacman"), script.as_bytes(), 0o700).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", PACMAN_BOUND_CHILD, "--nocapture"])
            .env_clear()
            .env("HOME", root)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            )
            .env("FLEA_BIN", root.join("bin/flea"))
            .env(PACMAN_BOUND_ENV, root)
            .env("FLEA_TEST_PROVENANCE_MODE", mode)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{mode}:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let pid = fs::read_to_string(&pid_file).unwrap();
        let proc_path = Path::new("/proc").join(pid.trim());
        let wait = Instant::now();
        while proc_path.exists() && wait.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !proc_path.exists(),
            "{mode}: hung pacman child was not reaped"
        );
    }
}

#[test]
fn isolated_hung_pacman_is_bounded_and_reaped() {
    let Some(root) = std::env::var_os(PACMAN_BOUND_ENV) else {
        return;
    };
    let root = PathBuf::from(root);
    let mode = std::env::var("FLEA_TEST_PROVENANCE_MODE").unwrap();
    let pid_file = root.join(format!("{mode}.pid"));
    let hang_flag = if mode == "hang-qqo" { "-Qqo" } else { "-Qi" };
    let mut timed = None;
    let (owner, package, standalone) = probe_with(|args, lc_c| {
        let child = spawn_pacman(args, lc_c)?;
        let deadline = if args.first() == Some(&OsStr::new(hang_flag)) {
            let ready = Instant::now();
            while !pid_file.exists() {
                assert!(
                    ready.elapsed() < Duration::from_secs(5),
                    "{mode}: hung pacman never published its child PID"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            let started = Instant::now();
            timed = Some(started);
            started + Duration::from_millis(150)
        } else {
            Instant::now() + Duration::from_secs(5)
        };
        finish_pacman(child, deadline)
    });
    let started = timed.expect("hung pacman invocation must run");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{mode}: hung pacman did not time out promptly"
    );
    if mode == "hang-qqo" {
        assert!(owner.is_empty());
        assert!(!standalone);
    } else {
        assert_eq!(owner, "flea");
    }
    assert_eq!(package, about::PackageFacts::default());
}
