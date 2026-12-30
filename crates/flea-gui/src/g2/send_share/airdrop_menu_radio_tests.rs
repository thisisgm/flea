use super::*;
use crate::g2::send_share::seams::{ProviderState, Wire};
use flea::ui_logic_context_menus::build::Context as MenuContext;
use flea::ui_logic_plugin_settings::builtin::AIRDROP;
use flea::ui_logic_send_share::providers::Facts;

// The menu's look lands before the status does, as a cold `flea-airdrop status` makes it.
#[gpui::test]
fn a_menu_opened_on_an_active_radio_lists_devices_once_the_status_answers(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    for (radio, browses) in [("on", 1), ("off", 0)] {
        let (root, cli, log) = stand_in(&format!("menu-radio-{radio}"));
        let script = format!(
            r#"#!/bin/sh
echo "$*" >> '{log}'
case "$1" in
    status) echo '{{"event":"status","backend":"native","radio":"{radio}","receiving":false}}' ;;
    browse) exec sleep 5 ;;
esac
"#,
            log = log.display()
        );
        std::fs::write(&cli, script).unwrap();
        let (backend, _lines) = Backend::test_lines();
        let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.settings.plugins.airdrop_enabled = true;
            let air = &mut shell.menu.providers.airdrop;
            air.facts(&cli);
            air.adapter = ready();
            let acts = air.menu_opened(super::super::join::now_ms(), &Seen::default());
            shell.airdrop_acts(0, acts, window, cx);
            assert!(!shell.menu.providers.airdrop.sendable());
            shell.airdrop_status(false, window, cx);
        });
        let started = Instant::now();
        let answered = |cx: &mut VisualTestContext| {
            shell.update(cx, |shell, _| {
                let air = &shell.menu.providers.airdrop;
                air.status.is_some() && !air.queries.reading
            })
        };
        while !(answered(&mut cx) && count(&log, "browse") == browses) {
            assert!(started.elapsed() < Duration::from_secs(5), "{radio}");
            settle(&mut cx, 20);
        }
        settle(&mut cx, 200);
        let (menu_on, receiving) = shell.update(&mut cx, |shell, _| {
            let mut context = MenuContext::default();
            shell.airdrop_context(0, &mut context);
            let page = shell.menu.providers.airdrop.page("/tmp", "host");
            (context.airdrop_on, page.receiving)
        });
        shell.update(&mut cx, |shell, _| {
            shell.menu.providers.airdrop.menu_closed();
            shell.menu.providers.airdrop_pids.stop(Proc::Browse);
        });
        cx.run_until_parked();
        let seen = count(&log, "browse");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!((menu_on, receiving, seen), (radio == "on", false, browses));
    }
}

// `status` says what the radio file holds, once the gate file is there; a browse finds one Mac.
fn gated(tag: &str) -> (PathBuf, String, PathBuf) {
    let (root, cli, log) = stand_in(tag);
    let script = format!(
        r#"#!/bin/sh
echo "$*" >> '{log}'
case "$1" in
    status) said=$(cat '{root}/radio')
        while [ ! -e '{root}/gate' ]; do sleep 0.02; done
        echo '{{"event":"status","backend":"native","radio":"'$said'","receiving":false}}' ;;
    browse) echo '{{"event":"peer","id":"86:08:04:8a:2b:f4","name":"A Mac","phone":false}}'
        exec sleep 5 ;;
esac
"#,
        log = log.display(),
        root = root.display()
    );
    std::fs::write(&cli, script).unwrap();
    std::fs::write(root.join("radio"), "on").unwrap();
    std::fs::write(root.join("gate"), "").unwrap();
    (root, cli, log)
}

fn open_menu(shell: &gpui::Entity<Shell>, cx: &mut VisualTestContext, id: u64, cli: &str) {
    shell.update_in(cx, |shell, window, cx| {
        shell.providers_menu_opened(0, id, window, cx);
        shell.airdrop_facts(0, cli, window, cx);
    });
}

fn until(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let started = Instant::now();
    while !done(cx) {
        assert!(started.elapsed() < Duration::from_secs(5), "{what}");
        settle(cx, 20);
    }
}

fn shell_for(cli: &str, cx: &mut TestAppContext) -> (gpui::Entity<Shell>, VisualTestContext) {
    let (backend, _lines) = Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    let facts = Facts {
        airdrop_command: cli.into(),
        ..Default::default()
    };
    let states = [ProviderState {
        plugin: AIRDROP.into(),
        enabled: true,
        failed: false,
    }];
    shell.update(&mut cx, |shell, _| {
        shell.settings.plugins.airdrop_enabled = true;
        shell.menu.providers.airdrop.facts(cli);
        shell.menu.providers.airdrop.adapter = ready();
        shell.menu.providers.sides[0].menu_opened(&NoWire, &facts, Some(&states), &[], 0);
    });
    (shell, cx)
}

struct NoWire;
impl Wire for NoWire {
    fn send(&self, _: String) -> bool {
        true
    }
}

// The radio went down behind a shut menu, and the look for its owner answers before the status does.
#[gpui::test]
fn a_menu_opened_again_browses_only_on_a_status_of_its_own(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let (root, cli, log) = gated("menu-radio-again");
    let (shell, mut cx) = shell_for(&cli, cx);
    let devices = |cx: &mut VisualTestContext| {
        shell.update(cx, |shell, _| {
            let air = &shell.menu.providers.airdrop;
            (air.sendable(), air.devices().len())
        })
    };
    open_menu(&shell, &mut cx, 1, &cli);
    until(&mut cx, "the first menu lists the Mac", |cx| {
        devices(cx) == (true, 1)
    });
    shell.update(&mut cx, |shell, _| shell.providers_menu_closed());

    std::fs::write(root.join("radio"), "off").unwrap();
    std::fs::remove_file(root.join("gate")).unwrap();
    open_menu(&shell, &mut cx, 2, &cli);
    until(&mut cx, "the second status is asked", |_| {
        count(&log, "status") == 2
    });
    settle(&mut cx, 300);
    assert_eq!(count(&log, "browse"), 1, "before the status answers");
    assert!(
        !devices(&mut cx).0,
        "the Mac listed before cannot be chosen"
    );
    std::fs::write(root.join("gate"), "").unwrap();
    until(&mut cx, "the radio reads off", |cx| {
        devices(cx) == (false, 0)
    });
    settle(&mut cx, 200);
    assert_eq!(count(&log, "browse"), 1, "after it");
    shell.update(&mut cx, |shell, _| shell.providers_menu_closed());

    std::fs::write(root.join("radio"), "on").unwrap();
    open_menu(&shell, &mut cx, 3, &cli);
    until(&mut cx, "a radio back up is browsed", |_| {
        count(&log, "browse") == 2
    });
    shell.update(&mut cx, |shell, _| shell.providers_menu_closed());
    settle(&mut cx, 50);
    let _ = std::fs::remove_dir_all(&root);
}

#[gpui::test]
fn a_status_asked_before_the_menu_opened_says_nothing_of_its_radio(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let (root, cli, log) = gated("menu-radio-late");
    std::fs::remove_file(root.join("gate")).unwrap();
    let (shell, mut cx) = shell_for(&cli, cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.airdrop_status(false, window, cx);
    });
    until(&mut cx, "the status is asked", |_| {
        count(&log, "status") == 1
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.providers_menu_opened(0, 1, window, cx);
    });
    std::fs::write(root.join("gate"), "").unwrap();
    until(&mut cx, "the status answers", |cx| {
        shell.update(cx, |shell, _| !shell.menu.providers.airdrop.queries.reading)
    });
    let sendable = shell.update(&mut cx, |shell, _| shell.menu.providers.airdrop.sendable());
    let _ = std::fs::remove_dir_all(&root);
    assert!(!sendable);
}
