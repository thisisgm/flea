//! A saved connection refused from its Edit Address card says so in the footer, and the line outlives the card (v0.3.12 failMount).
use super::*;

fn read(shell: &Entity<Shell>, name: &str, cx: &mut VisualTestContext) -> String {
    let (answer, receiver) = std::sync::mpsc::sync_channel(1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.ipc(
                crate::ipc::server::Event::Call {
                    request: flea::ipc::wire::Request::Call {
                        target: "flea".into(),
                        function: name.into(),
                        arguments: Vec::new(),
                    },
                    answer,
                },
                window,
                cx,
            )
        })
    });
    let reply = receiver.try_recv().expect("a synchronous IPC answer").reply;
    assert_eq!(reply.code, 0, "{name} is served: {reply:?}");
    reply.stdout.trim_end_matches('\n').to_string()
}

// `gio mount` exits 2 when the share is already mounted: the share opens and the password is not saved.
#[gpui::test]
fn a_ticked_password_the_open_mount_made_moot_is_said_in_the_footer(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    shell.update(&mut cx, |shell, cx| {
        let request = crate::g2::network_shares::mount::Request {
            id: 0,
            uri: "smb://gm@nas.test/media".into(),
            label: "Media".into(),
            origin: shell.network_origin(0),
            mounted: false,
            authenticated: true,
            password: Secret::from_bytes(b"fixture-password"),
            remember: true,
        };
        let service = shell.network().unwrap().service.clone();
        service.update(cx, |service, cx| service.open_share(request, 0, cx));
    });
    let helper = recorder.jobs.borrow().len() - 1;
    recorder.answer(helper, 2, "");
    cx.run_until_parked_with_frame();
    let info = *recorder.find("info").last().expect("exit 2 asks gio info");
    recorder.answer(info, 0, "local path: /fixture/mnt\n");
    frame(&mut cx);
    let words = shell.read_with(&cx, |shell, _| {
        shell.locale.catalog.tr("network.not_remembered")
    });
    assert_eq!(read(&shell, "statusPrimary", &mut cx), words);
    assert_eq!(read(&shell, "statusError", &mut cx), "true");
    assert!(recorder.find("secret-tool").is_empty());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn fix_fileops_2_refused_saved_connection_keeps_the_footer_line(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    let card = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.network().unwrap().bookmarks =
                PathBuf::from("/nonexistent/fix-fileops-2/bookmarks");
            let origin = shell.network_origin(0);
            let card = shell.network().unwrap().card.clone();
            card.update(cx, |card, cx| {
                assert!(card.location(
                    "smb://127.0.0.1/flea",
                    "Fixture share",
                    true,
                    origin,
                    window,
                    cx
                ));
            });
            card
        })
    });
    frame(&mut cx);
    cx.simulate_keystrokes("enter");
    frame(&mut cx);
    let mount = *recorder.mounts().last().expect("Retry runs gio mount");
    recorder.answer(mount, 1, "");
    cx.run_until_parked();
    let info = *recorder
        .find("info")
        .last()
        .expect("a failed mount asks gio info");
    recorder.answer(info, 1, "");
    frame(&mut cx);
    let refused = shell.read_with(&cx, |shell, _| shell.locale.catalog.tr("network.refused"));
    assert_eq!(
        read(&shell, "networkStatus", &mut cx),
        refused,
        "the card says it"
    );
    assert_eq!(
        read(&shell, "lastMessage", &mut cx),
        "",
        "the footer waits while the card owns Escape"
    );
    assert_eq!(read(&shell, "statusError", &mut cx), "false");
    cx.update(|_, cx| card.update(cx, |card, cx| card.close(cx)));
    frame(&mut cx);
    assert!(!cx.update(|_, cx| card.read(cx).model.opened));
    assert_eq!(
        read(&shell, "statusPrimary", &mut cx),
        refused,
        "the deferred error appears after the card closes"
    );
    assert_eq!(read(&shell, "statusError", &mut cx), "true");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
