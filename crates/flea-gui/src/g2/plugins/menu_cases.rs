use super::*;

#[gpui::test]
fn plugin_menu_runtime_action_is_mounted_and_the_real_executable_receives_only_the_validated_selection(
    cx: &mut TestAppContext,
) {
    let root = scratch();
    let (plugin, runtime) = plugin("checksums", &root);
    let mut fixture = open(cx, root.clone(), plugin);
    let received = Rc::new(RefCell::new(Vec::new()));
    let answers = received.clone();
    let run = runtime.clone();
    update(cx, fixture.handle, |shell, _, _| {
        shell.menu.plugin_runtime.dispatch = Some(Box::new(move |id, request| {
            assert_eq!(id, "example.checksums");
            let reply = run.request(request)?;
            answers.borrow_mut().push(reply.message.clone());
            Ok(reply.message)
        }));
    });
    fixture.menu(cx, 1, vec![0]);
    let entries = fixture.entries(cx);
    let at = entries
        .iter()
        .position(|r| r.action == "example.checksums:sha256")
        .expect("the real mounted card has the declared action");
    assert_eq!(entries[at].glyph, Some("hash"));
    let (key, svg) = crate::g2::context_menus::glyphs::mark("hash");
    assert!(
        crate::g2::context_menus::glyphs::known("hash")
            && key == "flea-menu:hash"
            && std::str::from_utf8(svg).unwrap().contains("M4 9h16"),
        "the row draws mn2's hash cut, not a blank lead"
    );
    assert!(
        crate::g2::plugin_settings::glyphs::glyph("hash").is_some(),
        "the plugin's Settings row draws the same mark"
    );
    assert!(entries[..at].iter().any(|row| row.id == "compress"));
    assert!(
        entries[at + 1].separator,
        "plugin actions end the archive group"
    );
    assert!(!entries[at].disabled);
    let validate = fixture.choose(cx, "example.checksums:sha256", "").unwrap();
    assert!(
        received.borrow().is_empty(),
        "no path reaches the executable before selection validation"
    );
    fixture.validated(cx, &validate, &[root.join("notes.txt")]);
    assert!(
        received.borrow().is_empty(),
        "the native prompt sends no run"
    );
    let revalidate = fixture.submit_input(cx, CHECKSUM).unwrap();
    assert_eq!(
        revalidate.get("id"),
        validate.get("id"),
        "the same capture is revalidated"
    );
    assert!(
        received.borrow().is_empty(),
        "submit still waits for fresh validation"
    );
    fixture.validated(cx, &revalidate, &[root.join("notes.txt")]);
    fixture.validated(cx, &validate, &[root.join("notes.txt")]);
    assert_eq!(
        received.borrow().len(),
        1,
        "duplicate validation never repeats an action"
    );
    assert_eq!(
        received.borrow()[0].get("message").and_then(Json::as_str),
        Some("Checksum matches.")
    );
    let receipt = std::fs::read_to_string(root.join("checksums/requests.jsonl")).unwrap();
    let requests = receipt
        .lines()
        .map(|line| jsondoc::parse(line).unwrap())
        .collect::<Vec<_>>();
    let run = requests
        .iter()
        .find(|r| r.get("op").and_then(Json::as_str) == Some("run"))
        .unwrap();
    assert_eq!(
        run.get("paths"),
        Some(&Json::Arr(vec![Json::Str(
            root.join("notes.txt").to_string_lossy().into()
        )]))
    );
    assert!(
        run.get("folder").is_none() && run.get("path").is_none() && run.get("cwd").is_none(),
        "selection-only actions receive no unselected folder or path field"
    );
    assert!(run
        .as_object()
        .unwrap()
        .iter()
        .all(|(key, _)| ["op", "action", "paths", "settings", "input"].contains(&key.as_str())));
    assert_eq!(
        run.get("input")
            .and_then(|v| v.get("checksum"))
            .and_then(Json::as_str),
        Some(CHECKSUM)
    );
    assert!(
        !receipt.contains("photo.png"),
        "the unselected cursor file is private"
    );
    runtime.shutdown();
}

#[gpui::test]
fn plugin_menu_runtime_mime_all_items_disabled_failed_and_hidden_are_live(cx: &mut TestAppContext) {
    let root = scratch();
    let (mut plugin, runtime) = plugin("checksums", &root);
    plugin.manifest.blocks.iter_mut().find(|(k, _)| k == "menuActions").unwrap().1 = jsondoc::parse(
        r#"[{"id":"sha256","label":"Verify Checksum…","glyph":"hash","when":{"mime":["text/*"],"minItems":1,"maxItems":2,"folders":false}}]"#).unwrap();
    let mut fixture = open(cx, root, plugin);
    let shown = |fixture: &Fixture, cx: &mut TestAppContext| {
        fixture
            .entries(cx)
            .iter()
            .any(|r| r.action == "example.checksums:sha256")
    };
    fixture.menu(cx, 0, vec![0]);
    assert!(shown(&fixture, cx));
    fixture.menu(cx, 1, vec![1]);
    assert!(!shown(&fixture, cx), "image MIME does not match text/*");
    fixture.menu(cx, 0, vec![0, 1]);
    assert!(!shown(&fixture, cx), "every selected item must match");
    fixture.menu(cx, 0, vec![0]);
    update(cx, fixture.handle, |shell, window, cx| {
        shell
            .menu
            .plugin_runtime
            .plugins
            .last_mut()
            .unwrap()
            .enabled = false;
        shell.provider_refresh(window, cx);
    });
    assert!(!shown(&fixture, cx));
    update(cx, fixture.handle, |shell, window, cx| {
        let plugin = shell.menu.plugin_runtime.plugins.last_mut().unwrap();
        plugin.enabled = true;
        plugin.failure = Some(manifest::Invalid::new("start", "fixture failed"));
        shell.provider_refresh(window, cx);
    });
    assert!(!shown(&fixture, cx));
    update(cx, fixture.handle, |shell, window, cx| {
        shell
            .menu
            .plugin_runtime
            .plugins
            .last_mut()
            .unwrap()
            .failure = None;
        shell.launch.settings.data =
            jsondoc::parse(r#"{"menu":{"hidden":["example.checksums"]}}"#).unwrap();
        shell.provider_refresh(window, cx);
    });
    assert!(!shown(&fixture, cx));
    assert!(fixture.choose(cx, "example.checksums:sha256", "").is_none());
    runtime.shutdown();
}

#[gpui::test]
fn plugin_menu_runtime_send_targets_mount_and_dispatch_to_the_real_executable(
    cx: &mut TestAppContext,
) {
    let root = scratch();
    let (plugin, runtime) = plugin("send-target", &root);
    let targets = runtime
        .request(jsondoc::parse(r#"{"op":"targets"}"#).unwrap())
        .unwrap()
        .message;
    let mut fixture = open(cx, root.clone(), plugin);
    let requests = Rc::new(RefCell::new(Vec::new()));
    let received = requests.clone();
    let run = runtime.clone();
    update(cx, fixture.handle, |shell, _, _| {
        shell
            .menu
            .plugin_runtime
            .targets
            .insert("example.send-target".into(), targets);
        shell.menu.plugin_runtime.dispatch = Some(Box::new(move |id, request| {
            assert_eq!(id, "example.send-target");
            let reply = run.request(request.clone())?;
            received.borrow_mut().push(request);
            Ok(reply.message)
        }));
    });
    fixture.menu(cx, 1, vec![0]);
    let entries = fixture.entries(cx);
    let row = entries
        .iter()
        .find(|r| r.action == "plugin-send:example.send-target")
        .expect("declared send row on the mounted card");
    let leaves = row.submenu.as_ref().unwrap();
    assert_eq!(leaves.len(), 2);
    assert!(!leaves[0].disabled);
    assert!(leaves[1].disabled && leaves[1].errored);
    assert!(
        leaves.iter().all(|r| r.hint.is_none()),
        "no state word widens the menu"
    );
    let validate = fixture
        .choose(cx, "plugin-send:example.send-target", "receiver")
        .unwrap();
    assert!(requests.borrow().is_empty());
    fixture.validated(cx, &validate, &[root.join("notes.txt")]);
    assert_eq!(requests.borrow().len(), 1);
    assert_eq!(
        requests.borrow()[0].get("paths"),
        Some(&Json::Arr(vec![Json::Str(
            root.join("notes.txt").to_string_lossy().into()
        )]))
    );
    fixture.validated(cx, &validate, &[root.join("notes.txt")]);
    assert_eq!(
        requests.borrow().len(),
        1,
        "duplicate validation cannot replay a send"
    );
    fixture.menu(cx, 0, vec![0]);
    let moved = fixture
        .choose(cx, "plugin-send:example.send-target", "receiver")
        .unwrap();
    update(cx, fixture.handle, |shell, _, _| {
        *shell.panes[0].as_mut().unwrap().selected = vec![1]
    });
    fixture.validated(cx, &moved, &[root.join("notes.txt")]);
    assert_eq!(
        requests.borrow().len(),
        1,
        "a changed capture sends nothing"
    );
    let receipt = std::fs::read_to_string(root.join("send-target/requests.jsonl")).unwrap();
    assert!(receipt.contains("\"op\": \"send\""));
    assert!(!receipt.contains("photo.png"));
    runtime.shutdown();
}

#[gpui::test]
fn plugin_menu_runtime_send_disabled_and_failed_plugins_remove_the_choice(cx: &mut TestAppContext) {
    let root = scratch();
    let (plugin, runtime) = plugin("send-target", &root);
    let mut fixture = open(cx, root, plugin);
    fixture.menu(cx, 0, vec![0]);
    let row = fixture
        .entries(cx)
        .into_iter()
        .find(|r| r.action == "plugin-send:example.send-target")
        .unwrap();
    assert!(row.disabled && row.errored && row.hint.is_none());
    update(cx, fixture.handle, |shell, window, cx| {
        shell
            .menu
            .plugin_runtime
            .plugins
            .last_mut()
            .unwrap()
            .enabled = false;
        shell.provider_refresh(window, cx);
    });
    assert!(!fixture
        .entries(cx)
        .iter()
        .any(|r| r.action == "plugin-send:example.send-target"));
    update(cx, fixture.handle, |shell, window, cx| {
        let plugin = shell.menu.plugin_runtime.plugins.last_mut().unwrap();
        plugin.enabled = true;
        plugin.failure = Some(manifest::Invalid::new("start", "failed"));
        shell.provider_refresh(window, cx);
    });
    assert!(!fixture
        .entries(cx)
        .iter()
        .any(|r| r.action == "plugin-send:example.send-target"));
    assert!(fixture
        .choose(cx, "plugin-send:example.send-target", "receiver")
        .is_none());
    runtime.shutdown();
}

#[test]
fn plugin_mark_reader_accepts_64_kib_and_rejects_more_or_missing() {
    use crate::g2::plugin_settings::load::read_mark;

    let root = Scratch(scratch());
    let folder = root.0.join("plugin");
    std::fs::create_dir(&folder).unwrap();
    let mark = folder.join("mark.svg");
    assert!(read_mark(mark.to_str().unwrap()).is_none());
    let mut data = vec![b'x'; 64 * 1024];
    std::fs::write(&mark, &data).unwrap();
    assert_eq!(&*read_mark(mark.to_str().unwrap()).unwrap(), &data);
    data.push(b'x');
    std::fs::write(&mark, data).unwrap();
    assert!(read_mark(mark.to_str().unwrap()).is_none());
}

#[test]
fn plugin_mark_reader_refuses_escape_links_directories_and_fifos() {
    use crate::g2::plugin_settings::load::read_mark;
    use std::os::unix::fs::symlink;

    let root = Scratch(scratch());
    let folder = root.0.join("plugin");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(root.0.join("outside.svg"), b"outside").unwrap();
    symlink(root.0.join("outside.svg"), folder.join("link.svg")).unwrap();
    symlink(&root.0, folder.join("link-dir")).unwrap();
    let fifo = folder.join("pipe.svg");
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    for path in [
        folder.join("../outside.svg"),
        folder.join("link.svg"),
        folder.join("link-dir/outside.svg"),
        folder,
    ] {
        assert!(read_mark(path.to_str().unwrap()).is_none(), "{path:?}");
    }
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(read_mark(fifo.to_str().unwrap())).unwrap());
    assert!(answer
        .recv_timeout(Duration::from_secs(2))
        .unwrap()
        .is_none());
}
