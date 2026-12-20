use super::*;
use crate::g2::device_rail::bfx_net_tests::Root;

#[test]
fn daemon_and_discovery_commands_read_back_live_state() {
    let root = Root::new();
    let cli = root.script("flux-cli", r#"#!/bin/sh
printf '%s\n' "$*" >> "$0.calls"
case "$*" in
  on) if [ -f "$0.off" ]; then unlink "$0.off"; fi; touch "$0.on";;
  off) if [ ! -f "$0.outside" ]; then touch "$0.off"; unlink "$0.on"; fi;;
  login) if [ ! -f "$0.off" ]; then touch "$0.on"; fi;;
  discover) test -f "$0.on";;
  'status --json')
    if [ ! -f "$0.on" ]; then
      printf 'fluxd is off\n' >&2
      exit 1
    fi
    printf '%s' '{"devices":[{"id":"phone","paired":true,"online":true}],"settings":{"downloadDir":"/mnt/Flux Inbox"}}';;
  *) exit 5;;
esac
"#);
    let checked =
        |request| checked_page(Some(Path::new(&cli)), request, "/home/u/Downloads".into());
    let start = checked(Command::Refresh);
    assert_eq!(start.status.unwrap().code, "off");
    assert_eq!(start.folder, "/home/u/Downloads");
    let on = checked(Command::On);
    assert!(!on.failed);
    assert!(on.status.unwrap().running());
    assert_eq!(on.folder, "/mnt/Flux Inbox");
    assert!(!checked(Command::Discover).failed);
    std::fs::write(root.0.join("flux-cli.outside"), "").unwrap();
    let refused = checked(Command::Off);
    assert!(refused.failed && refused.status.unwrap().running());
    std::fs::remove_file(root.0.join("flux-cli.outside")).unwrap();
    let off = checked(Command::Off);
    assert!(!off.failed);
    assert!(root.0.join("flux-cli.off").is_file());
    assert!(!root.0.join("flux-cli.on").exists());
    assert!(std::process::Command::new(&cli)
        .arg("login")
        .status()
        .unwrap()
        .success());
    assert!(!root.0.join("flux-cli.on").exists());
    assert_eq!(off.status.unwrap().code, "off");
    assert!(checked(Command::Discover).failed);
    assert_eq!(
        std::fs::read_to_string(root.0.join("flux-cli.calls")).unwrap(),
        "status --json\non\nstatus --json\ndiscover\nstatus --json\noff\nstatus --json\noff\nstatus --json\nlogin\ndiscover\nstatus --json\n",
    );
}

#[test]
fn missing_cli_reports_no_daemon_and_keeps_the_fallback() {
    let page = checked_page(None, Command::Refresh, "/home/u/Downloads".into());
    assert!(!page.installed);
    assert!(page.status.is_none());
    assert_eq!(page.folder, "/home/u/Downloads");
}

#[test]
fn oversized_flux_output_fails_and_reaps_the_command_group() {
    use super::super::flux_process::{capture, SHORT_BYTES};
    use std::{io::ErrorKind, time::Instant};

    let root = Root::new();
    for (name, redirect, cap) in [
        ("status-out", "", 4 * 1024 * 1024),
        ("status-err", ">&2", SHORT_BYTES),
    ] {
        let cli = root.script(
            name,
            &format!(
                "#!/bin/sh\nhead -c {} /dev/zero {redirect}\nsleep 15\n",
                cap + 1,
            ),
        );
        let start = Instant::now();
        let page = checked_page(Some(Path::new(&cli)), Command::Refresh, String::new());
        assert_eq!(page.status.unwrap().code, "statusFailed");
        assert!(start.elapsed().as_secs() < 10);
    }
    let cli = root.script(
        "noisy-command",
        "#!/bin/sh\nhead -c 262145 /dev/zero\nsleep 15\n",
    );
    let argv = argv(&cli, ["discover".into()]);
    assert_eq!(
        capture(&argv, STATUS_TIMEOUT_SECS, Some(SHORT_BYTES))
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidData
    );
}
