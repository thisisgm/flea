use super::*;

#[gpui::test]
fn u11_fix1_newer_success_supersedes_only_its_written_fields(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (writes, _queued) = std::sync::mpsc::channel();
    let (_updates, updates) = async_channel::unbounded();
    let mut cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let entity = cx.new(|cx| shell(backend, cx));
        entity.update(cx, |shell, cx| {
            shell.settings.worker = Some(super::super::store::Worker { writes, updates });
            shell.change_settings(patch(r#"{"density":"normal","display":{"textSize":{"mode":20},"hyprlandIcons":true}}"#), window, cx);
            shell.change_settings(patch(r#"{"density":"comfortable","display":{"textSize":{"mode":14}}}"#), window, cx);
            shell.receive_settings(Update::Failed { through: 1, keep: true }, window, cx);
            shell.receive_settings(Update::Loaded {
                document: flea::uistate::from_file(r#"{"density":"comfortable","display":{"textSize":{"mode":14}}}"#), through: 2, saved: true,
            }, window, cx);
            assert_eq!(shell.launch.settings.data.get("density").and_then(Json::as_str), Some("comfortable"));
            let size = flea::ui_logic_settings_pages::pages::at(&shell.launch.settings.data, &["display", "textSize"]).unwrap();
            assert_eq!(size.get("mode").and_then(Json::as_f64), Some(14.));
            assert_eq!(flea::ui_logic_settings_pages::pages::at(&shell.launch.settings.data, &["display", "hyprlandIcons"]).and_then(Json::as_bool), Some(true));
            assert_eq!(shell.settings.failed[0].1, patch(r#"{"display":{"hyprlandIcons":true}}"#));
            shell.change_settings(patch(r#"{"hidden":true}"#), window, cx);
            assert_eq!(shell.launch.settings.data.get("density").and_then(Json::as_str), Some("comfortable"));
        });
    });
}

#[gpui::test]
fn u11_fix1_view_keys_write_global_and_pane_choices_keep_folder_memory(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (entity, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = shell(backend, cx);
        shell.launch.settings.data =
            flea::uistate::from_file(r#"{"view":"list","folderViews":{"/other":"columns"}}"#);
        window.focus(&shell.focus, cx);
        shell
    });
    cx.simulate_keystrokes("ctrl-3");
    entity.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(shell.view, View::Grid);
        assert_eq!(
            shell
                .launch
                .settings
                .data
                .get("view")
                .and_then(Json::as_str),
            Some("grid")
        );
        let folders = shell.launch.settings.data.get("folderViews").unwrap();
        assert!(folders.get("/files").is_none());
        assert_eq!(
            folders.get("/other").and_then(Json::as_str),
            Some("columns")
        );
        shell.change_settings(patch(r#"{"rememberViewPerFolder":true}"#), window, cx);
        shell.choose_settings_view(View::Columns, window, cx);
        assert_eq!(shell.view, View::Columns);
        assert_eq!(
            shell
                .launch
                .settings
                .data
                .get("view")
                .and_then(Json::as_str),
            Some("grid")
        );
        assert_eq!(
            flea::ui_logic_settings_pages::pages::at(
                &shell.launch.settings.data,
                &["folderViews", "/files"]
            )
            .and_then(Json::as_str),
            Some("columns")
        );
        shell.apply_settings(
            flea::uistate::from_file(r#"{"view":"grid","rememberViewPerFolder":false}"#),
            window,
            cx,
        );
        shell.choose_settings_view(View::List, window, cx);
        assert_eq!(
            shell
                .launch
                .settings
                .data
                .get("view")
                .and_then(Json::as_str),
            Some("list")
        );
    });
}
