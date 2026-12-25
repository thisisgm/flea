use super::*;

fn menu_with_builtins(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> u64 {
    shell.update_in(cx, |shell, window, cx| {
        let host = shell.plugins.host.clone().unwrap();
        host.update(cx, |host, cx| {
            for (manifest, enabled) in flea::ui_logic_plugin_settings::builtin::manifests() {
                if host.plugins.iter().any(|p| p.manifest.id == manifest.id) {
                    continue;
                }
                host.plugins
                    .push(flea::ui_logic_plugin_settings::wire::Plugin {
                        manifest,
                        enabled,
                        source: flea::ui_logic_plugin_settings::wire::Source::Builtin,
                        failure: None,
                        identity: String::new(),
                        mark_path: String::new(),
                        settings: Vec::new(),
                        shelf: None,
                    });
            }
            cx.notify();
        });
        shell.prepare_plugin_menu(window, cx);
    });
    cx.run_until_parked();
    shell.update_in(cx, |shell, _, cx| {
        let host = shell.plugins.host.clone().unwrap();
        host.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    shell.update_in(cx, |shell, window, cx| {
        shell.open_menu(0, Some(0), (10., 10.), window, cx)
    });
    shell.read_with(cx, |s, _| s.menu.captured.as_ref().expect("menu").id)
}

fn answer_formats(
    fixture: &Fixture,
    id: u64,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> bool {
    let asked = fixture
        .pane_calls
        .iter()
        .any(|c| text(c, "c") == "formats" && num(c, "id") == id);
    if asked {
        let line = format!(
            r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"localsend":{{"installed":true,"command":"/usr/bin/localsend-cli","reason":""}}}}}}"#
        );
        shell.update_in(cx, |shell, window, cx| {
            shell.receive(0, crate::backend::Event::Producer(line), window, cx)
        });
    }
    asked
}

#[gpui::test]
fn a_menu_in_a_plugin_place_leaves_localsend_usable(cx: &mut TestAppContext) {
    let (mut fixture, shell, cx) = open(cx);
    fixture.include_builtins = true;
    let id = menu_with_builtins(&shell, cx);
    settle(&mut fixture, cx);
    let asked = answer_formats(&fixture, id, &shell, cx);
    settle(&mut fixture, cx);
    assert!(!asked, "a plugin place menu must not query send providers");
    let checking = shell.read_with(cx, |s, _| s.menu.providers.sides[0].localsend_checking());
    assert!(
        !checking,
        "LocalSend must not get stuck checking on a place"
    );
    shell.update_in(cx, |shell, window, cx| shell.retire_menu(window, cx));
    shell.read_with(cx, |s, _| {
        let backend = s.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
        backend.list("/local".into(), None, 1).unwrap();
        assert!(!backend.plugin_active());
    });
    settle(&mut fixture, cx);
    fixture.pane_calls.clear();
    let id = menu_with_builtins(&shell, cx);
    settle(&mut fixture, cx);
    assert!(
        answer_formats(&fixture, id, &shell, cx),
        "a local menu asks"
    );
    settle(&mut fixture, cx);
    let peers = |fixture: &Fixture| {
        fixture
            .pane_calls
            .iter()
            .filter(|c| text(c, "c") == "localsend" && text(c, "op") == "peers")
            .count()
    };
    assert_eq!(peers(&fixture), 0, "opening the menu discovered devices");
    shell.update_in(cx, |shell, _, _| {
        let backend = shell.panes[0]
            .as_ref()
            .and_then(|host| host.backend.as_ref());
        let catalog = shell.locale.catalog.clone();
        shell.menu.providers.sides[0]
            .scan_localsend_for_card(&crate::g2::send_share::join::Pipe(backend), &catalog);
    });
    settle(&mut fixture, cx);
    assert_eq!(peers(&fixture), 1, "an explicit card look asks once");
    // Returning to a plugin place hides cached send targets and never stalls activation.
    shell.update_in(cx, |shell, window, cx| shell.retire_menu(window, cx));
    navigate(&shell, Step::OpenPlace(PHOTOS.into()), cx);
    settle(&mut fixture, cx);
    let _ = menu_with_builtins(&shell, cx);
    settle(&mut fixture, cx);
    shell.update_in(cx, |shell, window, cx| {
        let mut ctx = flea::ui_logic_context_menus::build::Context::default();
        shell.provider_context(0, PHOTOS, &mut ctx);
        assert!(!ctx.localsend_installed && !ctx.taildrop_installed && !ctx.dropbox_installed);
        shell.menu.pending = Some(("plugin-send:flea.tailscale".into(), "peer".into()));
        assert!(!shell.provider_before_activation(window, cx));
    });
}
