use super::*;

#[test]
fn printer_setup_scopes_off_the_input_thread_and_reaps() {
    use crate::open::scope_tests::{assert_scope_child, scope_child, scope_fixture};

    let Some(fixture) = scope_fixture() else { return };
    fixture.script(
        "systemd-run",
        r#"#!/bin/sh
[ "$1" = --user ] && [ "$2" = --scope ] || exit 2
while [ "$1" != -- ]; do
    [ "$#" -gt 0 ] || exit 2
    shift
done
shift
[ "$#" -eq 1 ] && [ "$1" = system-config-printer ] || exit 3
printf '%s\n' "$$" > "$FLEA_TEST_SCOPE_ROOT/scoped.pid"
exec "$@"
"#,
    );
    fixture.script("system-config-printer", "#!/bin/sh\nexit 37\n");
    // The missing-interpreter case must not fall through to the host's printer setup.
    let path = std::env::var_os("PATH").unwrap();
    for name in ["timeout", "sh"] {
        let executable = std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
            .unwrap();
        std::os::unix::fs::symlink(executable, fixture.join(name)).unwrap();
    }
    let output = scope_child(&fixture, "tui::launch::tests::printer::printer_setup_child")
        .env("PATH", fixture.path())
        .output()
        .unwrap();
    assert_scope_child(output);
}

#[test]
fn printer_setup_child() {
    use crate::open::scope_tests::{read_auth, scope_root};
    use crate::tui::print;
    use std::os::unix::net::UnixListener;

    let Some(root) = scope_root() else { return };
    let manager = UnixListener::bind(root.join("systemd/private")).unwrap();
    let (mut wire, reader) = wire::echo_wire();
    let mut model = Model::new(root.clone(), &Json::Null);
    model.i18n = crate::i18n::test_catalogs::english();
    let map = Map::parse("[[text]]\nchar = \"?\"\naction = \"keymapSheet\"");
    let submit_setup = |model: &mut Model, wire: &mut wire::Wire| {
        print::open(model, wire, false).unwrap();
        let form = model.printing.card.as_mut().unwrap();
        form.queried = true;
        form.setup = flea::ui_logic_print_convert::printing::setup_argv();
        actions::key(model, &Key::named("Return", ""), &map, wire).unwrap();
        assert!(model.pending_launches.running(), "setup must run on the launch worker");
    };

    submit_setup(&mut model, &mut wire);
    let (mut stream, _) = manager.accept().unwrap();
    assert!(read_auth(&stream).starts_with(b"\0AUTH EXTERNAL "));
    actions::key(&mut model, &Key::character('?', ""), &map, &mut wire).unwrap();
    assert!(model.sheet, "input must dispatch while the scope probe waits");
    assert!(!root.join("scoped.pid").exists());
    stream.write_all(b"OK 0123456789abcdef\r\n").unwrap();
    model.wait_for_terminal_launches();
    let pid = fs::read_to_string(root.join("scoped.pid")).unwrap();
    assert!(!Path::new("/proc").join(pid.trim()).exists(), "unreaped setup child");
    assert_eq!(
        model.error,
        model.i18n.tr_args(
            "tui.launch.could_not_finish",
            &[&model.i18n.tr("dialogs.output.setup"), "exit status: 37"],
        ),
    );

    drop(manager);
    model.sheet = false;
    fs::write(root.join("system-config-printer"), "#!/nonexistent/flea-interpreter\n").unwrap();
    submit_setup(&mut model, &mut wire);
    model.wait_for_terminal_launches();
    assert!(model.error.contains("system-config-printer"), "{}", model.error);
    wire::finish(wire, reader);
}
