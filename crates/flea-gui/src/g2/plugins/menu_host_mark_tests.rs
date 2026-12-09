use super::*;
use crate::g2::context_menus::ipc::MenuAdapter;

const SEND_ROW: &str = "plugin-send:example.send-target";
const CIRCLE: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><circle cx='12' cy='12' r='9'/></svg>";
const SQUARE: &[u8] =
    b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><path d='M0 0h24v24H0z'/></svg>";

fn send_row_glyph(fixture: &Fixture, cx: &mut TestAppContext) -> Option<String> {
    update(cx, fixture.handle, |shell, _, _| {
        let menu = shell.menu.menu.borrow();
        let adapter = MenuAdapter {
            menu: &menu,
            origin: (0., 0.),
        };
        let model = jsondoc::parse(&adapter.model(&shell.locale.catalog)).unwrap();
        let row = model
            .as_array()?
            .iter()
            .find(|row| row.get("action").and_then(Json::as_str) == Some(SEND_ROW))?;
        row.get("glyph").and_then(Json::as_str).map(str::to_owned)
    })
}

fn reload(fixture: &Fixture, cx: &mut TestAppContext) {
    update(cx, fixture.handle, |shell, _, cx| {
        shell.plugins.host.as_ref().unwrap().read(cx).refresh();
    });
}

fn mark(fixture: &Fixture, cx: &mut TestAppContext) -> Option<PluginMark> {
    fixture
        .entries(cx)
        .into_iter()
        .find(|row| row.action == SEND_ROW)?
        .mark
}

#[gpui::test]
fn plugin_menu_runtime_host_send_row_draws_the_mark_its_manifest_declares(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let root = scratch();
    let (plugin, runtime) = plugin("send-target", &root);
    runtime.shutdown();
    drop(runtime);
    let mut fixture = open(cx, root.clone(), plugin.clone());
    let folder = attach(cx, &mut fixture, &root, "send-target", &plugin);
    fixture.menu(cx, 1, vec![0]);
    wait(cx, |cx| {
        send_row_glyph(&fixture, cx).as_deref() == Some("network")
    });

    let mark_path = folder.join("mark.svg");
    std::fs::write(&mark_path, CIRCLE).unwrap();
    let manifest_path = folder.join("manifest.json");
    let manifest = std::fs::read_to_string(&manifest_path).unwrap();
    std::fs::write(
        &manifest_path,
        manifest.replacen("\"kinds\"", "\"mark\": \"mark.svg\",\n  \"kinds\"", 1),
    )
    .unwrap();

    reload(&fixture, cx);
    wait(cx, |cx| {
        send_row_glyph(&fixture, cx).as_deref() == Some("plugin")
    });
    let first = mark(&fixture, cx).unwrap();
    assert_eq!(&*first.svg, CIRCLE);
    assert_eq!(first.path, mark_path.to_str().unwrap());

    std::fs::write(&mark_path, SQUARE).unwrap();
    reload(&fixture, cx);
    wait(cx, |cx| {
        mark(&fixture, cx).is_some_and(|mark| &*mark.svg == SQUARE)
    });
    assert_ne!(mark(&fixture, cx).unwrap().fingerprint, first.fingerprint);

    std::fs::write(&mark_path, vec![b' '; 64 * 1024 + 1]).unwrap();
    reload(&fixture, cx);
    wait(cx, |cx| {
        send_row_glyph(&fixture, cx).as_deref() == Some("network")
    });
    assert!(mark(&fixture, cx).is_none());

    std::fs::rename(&folder, root.join("uninstalled")).unwrap();
    reload(&fixture, cx);
    wait(cx, |cx| send_row_glyph(&fixture, cx).is_none());
    std::fs::remove_file(root.join("uninstalled/mark.svg")).unwrap();
    std::fs::rename(root.join("uninstalled"), &folder).unwrap();
    reload(&fixture, cx);
    wait(cx, |cx| {
        send_row_glyph(&fixture, cx).as_deref() == Some("network")
    });
    assert!(mark(&fixture, cx).is_none());
    stop(cx, &fixture);
}
