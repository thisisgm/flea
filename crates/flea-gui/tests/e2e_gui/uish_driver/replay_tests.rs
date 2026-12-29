use super::super::Sandbox;
use super::*;

#[test]
fn uish_driver_replays_queued_key_behind_reread() {
    let sandbox = Sandbox::new("queued-reread");
    let home = sandbox.0.join("home");
    fs::create_dir(&home).unwrap();
    let backend = std::env::var_os("FLEA_BIN").map_or_else(
        || {
            let driver = std::env::current_exe().unwrap();
            driver
                .ancestors()
                .skip(1)
                .map(|directory| directory.join("flea"))
                .find(|candidate| candidate.is_file())
                .expect("build the production flea binary first")
        },
        PathBuf::from,
    );
    crate::child::run_child(
        "uish_driver::host::replay_tests::queued_key_child",
        |child| {
            child
                .env("FLEA_UISH_ROOT", &sandbox.0)
                .env("FLEA_BIN", backend)
                .env("HOME", home)
                .env("XDG_RUNTIME_DIR", &sandbox.0)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_STATE_HOME")
                .env_remove("XDG_CACHE_HOME")
                .env_remove("XDG_DATA_HOME");
        },
    )
    .unwrap();
}

#[test]
#[ignore = "requires the isolated mounted-host environment"]
fn queued_key_child() {
    let mut host = Host::new();
    let fixture = host.root.join("rows");
    fs::create_dir(&fixture).unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(fixture.join(name), name).unwrap();
    }
    let opened = host
        .command(&object([
            ("op", text("open")),
            ("path", text(fixture.display())),
        ]))
        .unwrap();
    let identity = word(&opened, "window").unwrap();
    let window = host.windows[identity].window;
    let pane_state = |host: &mut Host| {
        window
            .update(&mut host.cx, |root, _, cx| {
                let shell = root.shell.read(cx);
                let pane = shell.pane(shell.focus_side).unwrap();
                (
                    pane.busy(),
                    pane.list_requests,
                    pane.held.total,
                    pane.cursor,
                )
            })
            .unwrap()
    };
    host.wait_until("initial listing did not land", |host| {
        let (busy, _, total, _) = pane_state(host);
        !busy && total == 2
    })
    .unwrap();
    let (_, requests, _, _) = pane_state(&mut host);

    // Leave the executor parked across both inputs so the backend cannot land between them.
    for key in ["f5", "down"] {
        assert!(
            input::deliver(&mut host.cx, window, "key", &object([("key", text(key))])).unwrap()
        );
        assert_eq!(pane_state(&mut host), (true, requests + 1, 2, 0));
    }
    host.wait_until("same-folder re-read did not land", |host| {
        !pane_state(host).0
    })
    .unwrap();
    assert_eq!(pane_state(&mut host), (false, requests + 1, 2, 1));
    assert_eq!(opened.get("active"), Some(&Json::Bool(true)));
    host.teardown().unwrap();
}
