use super::{preference, probe_config, FONTCONFIG_DROPIN_CAP};
use crate::presentation::{
    fixture::{Fixture, SHELL_GUARD},
    service::TICK,
    source::Sources,
    Service, Snapshot,
};
use std::{
    fs,
    os::unix::fs::symlink,
    process::{Command, Output},
    time::Duration,
};

const WORKER_FIXTURE: &str = "FLEA_TEST_FONTCONFIG_WORKER";

fn worker_child(fixture: &Fixture, name: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            &format!("{}::{name}", module_path!().split_once("::").unwrap().1),
            "--nocapture",
        ])
        .env(WORKER_FIXTURE, fixture.path())
        .env("HOME", fixture.path())
        .env("XDG_CONFIG_HOME", fixture.path().join("config"))
        .env("XDG_STATE_HOME", fixture.path().join("state"))
        .env_remove("FONTCONFIG_FILE")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    command
}

fn worker_output(output: &Output) -> &str {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}{stderr}"
    );
    stderr
}

fn next_snapshot(reader: &async_channel::Receiver<Snapshot>) -> Snapshot {
    futures_lite::future::block_on(futures_lite::future::or(
        async { reader.recv().await.unwrap() },
        async {
            async_io::Timer::after(Duration::from_secs(10)).await;
            panic!("presentation worker did not publish")
        },
    ))
}

#[test]
fn linked_fontconfig_dropins_reload_when_only_the_external_target_changes() {
    if let Some(root) = std::env::var_os(WORKER_FIXTURE) {
        let fixture = Fixture::open(root.into()).unwrap();
        let home = fixture.path();
        let dir = home.join("config/fontconfig/conf.d");
        let target = home.join("dotfiles/mono.conf");
        let (service, initial) =
            Service::start_with(Sources::current(), Duration::from_secs(3600), || {});
        assert_eq!(initial.fonts.family, "DejaVu Sans Mono");
        let reader = service.subscribe();
        next_snapshot(&reader);
        // A publish from the shell file guarantees the watcher has armed.
        fixture.write(
            &home.join(".config/omarchy/shell.toml"),
            "[font]\nbase-size=19\n",
        );
        assert_eq!(next_snapshot(&reader).fonts.base, 19);
        fixture.write(&target, preference("Fira Code"));
        assert_eq!(next_snapshot(&reader).fonts.family, "Fira Code");

        let next = home.join("dotfiles/next.conf");
        fixture.write(&next, preference("Liberation Mono"));
        let link = dir.join("99-next.conf");
        fixture.check(&link).unwrap();
        symlink(&next, link).unwrap();
        assert_eq!(next_snapshot(&reader).fonts.family, "Liberation Mono");
        fixture.write(&next, preference("Iosevka"));
        assert_eq!(next_snapshot(&reader).fonts.family, "Iosevka");
        return;
    }
    let fixture = Fixture::new("linked-live-fontconfig");
    let dir = fixture.path().join("config/fontconfig/conf.d");
    let target = fixture.path().join("dotfiles/mono.conf");
    fixture.write(&target, preference("DejaVu Sans Mono"));
    fixture.mkdir(&dir);
    let link = dir.join("99-mono.conf");
    fixture.check(&link).unwrap();
    symlink(target, link).unwrap();
    let config = probe_config(&fixture, &dir);
    let output = worker_child(
        &fixture,
        "linked_fontconfig_dropins_reload_when_only_the_external_target_changes",
    )
    .env("FONTCONFIG_FILE", config)
    .output()
    .unwrap();
    fixture.cleanup();
    worker_output(&output);
}

#[test]
fn capped_fontconfig_polls_do_not_repeat_idle_probes_or_the_warning() {
    if let Some(root) = std::env::var_os(WORKER_FIXTURE) {
        let fixture = Fixture::open(root.into()).unwrap();
        let home = fixture.path();
        let (service, initial) = Service::start();
        assert_eq!(initial.fonts.family, "DejaVu Sans Mono");
        let reader = service.subscribe();
        next_snapshot(&reader);
        std::thread::sleep(TICK * 4);
        let count = || {
            fs::read_to_string(home.join("count"))
                .unwrap()
                .lines()
                .count()
        };
        assert_eq!(count(), 1, "idle fallback polls launched font probes");

        // The scan caps directory entries and skips .txt files.
        fixture.write(&home.join("answer"), "Fira Code");
        let sources = Sources::current();
        let before = sources.stamps();
        assert!(before.fontconfig.overflow);
        fixture.write(&home.join("config/fontconfig/conf.d/000.txt"), "edited");
        assert_eq!(sources.stamps(), before, "the drop-in edit changed stamps");
        assert_eq!(next_snapshot(&reader).fonts.family, "Fira Code");
        assert!(count() > 1);
        return;
    }
    let fixture = Fixture::new("capped-live-fontconfig");
    let home = fixture.path();
    let dir = home.join("config/fontconfig/conf.d");
    for at in 0..=FONTCONFIG_DROPIN_CAP {
        fixture.write(&dir.join(format!("{at:03}.txt")), "");
    }
    // A refused optional watch forces real 500 ms polling even if tests run as root.
    let gtk = home.join("config/gtk-3.0");
    fixture.check(&gtk).unwrap();
    symlink("gtk-3.0", gtk).unwrap();
    fixture.write(&home.join("answer"), "DejaVu Sans Mono");
    let probe = home.join("bin/fc-match");
    fixture.write(
        &probe,
        format!(
            "#!/bin/sh\n{SHELL_GUARD}\nroot=\"${{0%/bin/fc-match}}\"\nguard \"$root\" \"$root/count\" '{}'\necho x >> \"$root/count\"\nexec cat \"$root/answer\"",
            Fixture::parent().display(),
        ),
    );
    fixture.executable(&probe);
    let output = worker_child(
        &fixture,
        "capped_fontconfig_polls_do_not_repeat_idle_probes_or_the_warning",
    )
    .env(
        "PATH",
        format!("{}:/usr/bin:/bin", home.join("bin").display()),
    )
    .output()
    .unwrap();
    fixture.cleanup();
    let stderr = worker_output(&output);
    assert!(stderr.contains("changes wait for the poll"), "{stderr}");
    assert_eq!(
        stderr.matches("bypassing the font cache").count(),
        1,
        "{stderr}"
    );
}
