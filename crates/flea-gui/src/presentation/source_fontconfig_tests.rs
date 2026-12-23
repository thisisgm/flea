use super::{bundled_font::BUNDLED_FAMILY, Sources, FONTCONFIG_DROPIN_CAP};
use crate::presentation::{
    diagnostics::Diagnostics, face, face_cache, fixture::Fixture, wake::DirWatch,
};
use std::{fs, io, path::Path, process::Command, time::Duration};

fn standalone(fixture: &Fixture) -> Sources {
    let home = fixture.path();
    Sources::from_dirs(home.into(), home.join("config"), home.join("state"))
}

fn font_rule(family: &str) -> String {
    format!(
        r#"  <match target="font">
    <edit name="family" mode="assign"><string>{family}</string></edit>
  </match>"#
    )
}

fn preference(family: &str) -> String {
    format!("<fontconfig>\n{}\n</fontconfig>", font_rule(family))
}

// Give fc-match a known face so the tests can run without the host's font packages.
fn probe_config(fixture: &Fixture, input: &Path) -> std::path::PathBuf {
    let root = fixture.path();
    let fonts = root.join("fonts");
    fixture.write(
        &fonts.join("Regular.ttf"),
        include_bytes!("../../assets/fonts/JetBrainsMonoNL-Regular.ttf"),
    );
    let config = root.join("test-fontconfig.conf");
    fixture.write(
        &config,
        format!(
            r#"<?xml version="1.0"?>
<fontconfig>
  <dir>{}</dir>
  <cachedir>{}</cachedir>
  {}
  <include ignore_missing="yes">{}</include>
</fontconfig>"#,
            fonts.display(),
            root.join("cache").display(),
            font_rule("Liberation Mono"),
            input.display(),
        ),
    );
    config
}

fn resolved(sources: &Sources, probe: impl FnOnce() -> Command) -> String {
    let (inputs, failures) = sources.read_for_launch();
    assert!(failures.is_empty(), "{failures:?}");
    let (snapshot, error) =
        sources.resolve_with(&inputs, BUNDLED_FAMILY, None, probe, face::PATIENT);
    assert!(error.is_none(), "{error:?}");
    snapshot.fonts.family
}

fn fc_match(config: &Path) -> Command {
    let mut command = face::fc_match();
    command.env("FONTCONFIG_FILE", config);
    command
}

#[test]
fn cold_fontconfig_dropin_preserves_dejavu_sans_mono() {
    let fixture = Fixture::new("cold-fontconfig-dropin");
    let dropin = fixture
        .path()
        .join("config/fontconfig/conf.d/99-user-mono.conf");
    fixture.write(&dropin, preference("DejaVu Sans Mono"));
    let config = probe_config(&fixture, dropin.parent().unwrap());
    let sources = standalone(&fixture);
    assert!(!sources.cache.exists());
    assert_eq!(resolved(&sources, || fc_match(&config)), "DejaVu Sans Mono");
    fixture.cleanup();
}

#[test]
fn legacy_fonts_conf_preserves_the_matched_stock_family() {
    legacy_preference(".fonts.conf");
}

#[test]
fn legacy_fontconfig_dropin_preserves_the_matched_stock_family() {
    legacy_preference(".fonts.conf.d/99-mono.conf");
}

fn legacy_preference(path: &str) {
    let fixture = Fixture::new("legacy-fontconfig");
    let input = fixture.path().join(path);
    fixture.write(&input, preference("DejaVu Sans Mono"));
    let config = probe_config(&fixture, &input);
    assert_eq!(
        resolved(&standalone(&fixture), || fc_match(&config)),
        "DejaVu Sans Mono"
    );
    fixture.cleanup();
}

#[test]
fn fontconfig_file_override_preserves_the_matched_stock_family() {
    const CHILD: &str = "FLEA_TEST_FONTCONFIG_OVERRIDE";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(
            resolved(&Sources::current(), face::fc_match),
            "DejaVu Sans Mono"
        );
        return;
    }
    let fixture = Fixture::new("fontconfig-file-override");
    let input = fixture.path().join("custom.conf");
    fixture.write(&input, preference("DejaVu Sans Mono"));
    let config = probe_config(&fixture, &input);
    let sources = standalone(&fixture);
    assert_eq!(resolved(&sources, || fc_match(&config)), BUNDLED_FAMILY);
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!(
                "{}::fontconfig_file_override_preserves_the_matched_stock_family",
                module_path!().split_once("::").unwrap().1
            ),
        ])
        .env(CHILD, "1")
        .env("FONTCONFIG_FILE", &config)
        .env("HOME", fixture.path())
        .env("XDG_CONFIG_HOME", fixture.path().join("config"))
        .env("XDG_STATE_HOME", fixture.path().join("state"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fixture.cleanup();
}

#[test]
fn adding_editing_and_removing_a_dropin_refreshes_warm_font_cache() {
    let fixture = Fixture::new("warm-fontconfig-dropin");
    let dir = fixture.path().join("config/fontconfig/conf.d");
    let dropin = dir.join("99-user-mono.conf");
    let config = probe_config(&fixture, &dir);
    let sources = standalone(&fixture);
    let resolve = || resolved(&sources, || fc_match(&config));

    assert_eq!(resolve(), BUNDLED_FAMILY);
    assert_eq!(
        resolved(&sources, || panic!("expected cache hit")),
        BUNDLED_FAMILY
    );
    fixture.write(&dropin, preference("DejaVu Sans Mono"));
    assert_eq!(resolve(), "DejaVu Sans Mono");
    assert_eq!(
        resolved(&sources, || panic!("expected cache hit")),
        "DejaVu Sans Mono"
    );
    fixture.write(&dropin, preference("Fira Code"));
    assert_eq!(resolve(), "Fira Code");
    fixture.check(&dropin).unwrap();
    fs::remove_file(&dropin).unwrap();
    assert_eq!(resolve(), BUNDLED_FAMILY);
    assert_eq!(
        resolved(&sources, || panic!("expected cache hit")),
        BUNDLED_FAMILY
    );
    fixture.cleanup();
}

#[test]
fn oversized_fontconfig_dropins_keep_the_match_and_bypass_the_cache() {
    let fixture = Fixture::new("capped-fontconfig");
    let dir = fixture.path().join("config/fontconfig/conf.d");
    let mut sources = standalone(&fixture);
    let watches = sources.dirs(&sources.stamps().fontconfig.links);
    assert!(watches.contains(&DirWatch::from(dir.clone())));
    for at in 0..=FONTCONFIG_DROPIN_CAP {
        fixture.write(
            &dir.join(format!("{at:03}.conf")),
            preference("DejaVu Sans Mono"),
        );
    }
    let config = probe_config(&fixture, &dir);
    sources.diagnostics = Diagnostics::pending();
    let (inputs, failures) = sources.read_for_launch();
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(inputs.fontconfig.stamps.files.len(), FONTCONFIG_DROPIN_CAP);
    assert!(inputs.fontconfig.overflow);
    assert!(sources.dirs(&inputs.fontconfig.links) == watches);
    let resolve = || {
        let (snapshot, error) = sources.resolve_with(
            &inputs,
            BUNDLED_FAMILY,
            None,
            || fc_match(&config),
            face::PATIENT,
        );
        assert!(error.is_none(), "{error:?}");
        assert_eq!(snapshot.fonts.family, "DejaVu Sans Mono");
    };
    resolve();
    assert!(!sources.cache.exists());
    let Diagnostics::Pending(messages) = &sources.diagnostics else {
        unreachable!();
    };
    assert_eq!(
        messages.lock().unwrap().as_deref().unwrap(),
        &[format!(
            "flea-gui: presentation fontconfig: drop-in scan reached the {FONTCONFIG_DROPIN_CAP}-entry limit; bypassing the font cache"
        )]
    );

    // Seed a hit for the partial stamp set to prove it is neither read nor overwritten.
    face_cache::family_within(
        &inputs.required.0[super::FONTCONFIG],
        &inputs.fontconfig.stamps,
        Some(&sources.cache),
        || {
            let mut command = Command::new("printf");
            command.arg("Cached Mono");
            command
        },
        face::PATIENT,
        &sources.diagnostics,
    )
    .unwrap();
    let seeded = fs::read(&sources.cache).unwrap();
    resolve();
    assert_eq!(fs::read(&sources.cache).unwrap(), seeded);
    fixture.cleanup();
}

#[test]
fn dropin_limit_is_shared_and_counts_non_config_entries() {
    let fixture = Fixture::new("shared-fontconfig-limit");
    let home = fixture.path();
    let dir = home.join("config/fontconfig/conf.d");
    for at in 1..FONTCONFIG_DROPIN_CAP {
        fixture.write(&dir.join(format!("{at}.txt")), "");
    }
    let sources = standalone(&fixture);
    let scan = sources.stamps().fontconfig;
    assert!(!scan.overflow);
    assert!(scan.stamps.files.is_empty());

    for name in ["10-first.conf", "20-second.conf"] {
        fixture.write(&home.join(".fonts.conf.d").join(name), "<fontconfig/>");
    }
    let scan = sources.stamps().fontconfig;
    assert!(scan.overflow);
    assert_eq!(scan.stamps.files.len(), 1);
    fixture.cleanup();
}

#[test]
fn standalone_probe_failure_and_timeout_preserve_the_supplied_family() {
    let fixture = Fixture::new("standalone-probe-failure");
    let sources = standalone(&fixture);
    let (inputs, failures) = sources.read_for_launch();
    assert!(failures.is_empty());
    assert!(!sources.omarchy_dir());
    for fallback in ["Fira Code", BUNDLED_FAMILY] {
        for (program, args, expected) in [
            (
                "sh",
                ["-c", "exit 1"].as_slice(),
                io::ErrorKind::InvalidData,
            ),
            ("sleep", ["30"].as_slice(), io::ErrorKind::TimedOut),
        ] {
            let (snapshot, failure) = sources.resolve_with(
                &inputs,
                fallback,
                None,
                || {
                    let mut command = Command::new(program);
                    command.args(args);
                    command
                },
                if program == "sleep" {
                    Duration::from_millis(50)
                } else {
                    face::PATIENT
                },
            );
            assert_eq!(failure.unwrap().kind(), expected);
            assert_eq!(snapshot.fonts.family, fallback);
            assert!(!sources.cache.exists());
        }
    }
    fixture.cleanup();
}

#[test]
fn fontconfig_path_override_bypasses_the_cache_and_preserves_the_match() {
    const CHILD: &str = "FLEA_TEST_FONTCONFIG_PATH_OVERRIDE";
    if std::env::var_os(CHILD).is_some() {
        let sources = Sources::current();
        assert_eq!(resolved(&sources, face::fc_match), "DejaVu Sans Mono");
        assert!(!sources.cache.exists());
        return;
    }
    let fixture = Fixture::new("fontconfig-path-override");
    let custom_dir = fixture.path().join("etc-fonts");
    let input = custom_dir.join("99-mono.conf");
    fixture.write(&input, preference("DejaVu Sans Mono"));
    let config = probe_config(&fixture, &input);
    fixture.write(
        &custom_dir.join("fonts.conf"),
        fs::read_to_string(&config).unwrap(),
    );
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!(
                "{}::fontconfig_path_override_bypasses_the_cache_and_preserves_the_match",
                module_path!().split_once("::").unwrap().1
            ),
        ])
        .env(CHILD, "1")
        .env_remove("FONTCONFIG_FILE")
        .env("FONTCONFIG_PATH", &custom_dir)
        .env("HOME", fixture.path())
        .env("XDG_CONFIG_HOME", fixture.path().join("config"))
        .env("XDG_STATE_HOME", fixture.path().join("state"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fixture.cleanup();
}

#[test]
fn system_fontconfig_changes_invalidate_the_warm_font_cache() {
    let fixture = Fixture::new("system-fontconfig-invalidate");
    let sys_dir = fixture.path().join("etc-fonts");
    let sys_conf = sys_dir.join("fonts.conf");
    let sys_dropins = sys_dir.join("conf.d");
    fixture.write(&sys_conf, "<fontconfig/>");
    fixture.mkdir(&sys_dropins);
    let mut sources = standalone(&fixture);
    sources
        .fontconfig
        .set_system_paths(vec![sys_conf.clone()], vec![sys_dropins.clone()]);
    let probe = |family: &'static str| {
        move || {
            let mut cmd = Command::new("printf");
            cmd.arg(family);
            cmd
        }
    };

    // System /etc/fonts files alone do not count as a user preference override.
    assert_eq!(
        resolved(&sources, probe("DejaVu Sans Mono")),
        BUNDLED_FAMILY
    );
    assert_eq!(
        resolved(&sources, || panic!("expected warm cache hit")),
        BUNDLED_FAMILY
    );

    // Updating a system drop-in invalidates the cache key so the next launch re-probes.
    let dropin = sys_dropins.join("60-latin.conf");
    fixture.write(&dropin, preference("Fira Code"));
    assert_eq!(resolved(&sources, probe("Fira Code")), "Fira Code");
    assert_eq!(
        resolved(&sources, || panic!(
            "expected cache hit after system update"
        )),
        "Fira Code"
    );
    fixture.cleanup();
}

#[path = "source_fontconfig_worker_tests.rs"]
mod worker_tests;
