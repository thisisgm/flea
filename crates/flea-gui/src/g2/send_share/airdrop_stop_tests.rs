use super::*;

#[gpui::test]
fn standalone_off_reports_one_warning_on_error_and_none_on_success(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    for (tag, response, expected) in [
        (
            "off-clean",
            r#"echo '{"event":"receiver_state","state":"stopped"}'"#,
            vec![],
        ),
        (
            "off-fails",
            r#"echo '{"event":"failed","code":"no_radio","reason":"could not restore Wi-Fi"}'; exit 3"#,
            vec!["could not restore Wi-Fi"],
        ),
    ] {
        let (root, cli, log) = stand_in(tag);
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$1 $2\" in\n 'receive stop') {response} ;;\nesac\n",
            log.display(),
        );
        std::fs::write(&cli, script).unwrap();
        let (backend, _lines) = Backend::test_lines();
        let shell = cx.add_window(|_, cx| shell_with(backend, cx));
        shell
            .update(cx, |shell, window, cx| {
                let air = &mut shell.menu.providers.airdrop;
                air.facts(&cli);
                air.status = status(
                    r#"{"event":"status","receiving":true,"audience":"everyone","dir":"/active"}"#,
                );
                shell.airdrop_receiving("off", "/active", window, cx);
            })
            .unwrap();
        until(cx, || count(&log, "receive stop ") == 1);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            let errors = shell
                .update(cx, |shell, _, cx| {
                    if shell.menu.providers.airdrop.transitioning() {
                        return None;
                    }
                    Some(shell.status_messages(cx, |messages, _| {
                        messages
                            .errors()
                            .iter()
                            .map(|error| error.text.clone())
                            .collect::<Vec<_>>()
                    }))
                })
                .unwrap();
            if let Some(errors) = errors {
                let reasons: Vec<_> = errors
                    .iter()
                    .map(|error| {
                        error
                            .split_whitespace()
                            .skip(2)
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .collect();
                assert_eq!(reasons, expected);
                break;
            }
            assert!(Instant::now() < deadline, "standalone Off did not complete");
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
