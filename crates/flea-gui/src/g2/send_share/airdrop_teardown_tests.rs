use super::*;

fn hold_radio_exit(cx: &mut TestAppContext, tag: &str) -> (PathBuf, WindowHandle<Shell>) {
    let (root, windows) = fixture(cx, tag);
    let window = windows[0].0;
    fs::write(root.join("hold-radio-exit"), "").unwrap();
    open_pane(cx, window);
    pick(cx, window, "everyone");
    until(cx, || count(&root.join("argv.log"), "receive --json") == 1);
    pick(cx, window, "off");
    until(cx, || root.join("radio-exiting").exists());
    assert!(!page(cx, window).receiving);
    (root, window)
}

fn release_sample_after_exit(cx: &mut TestAppContext, root: &Path, window: WindowHandle<Shell>) {
    until(cx, || root.join("probe-sampled").is_file());
    assert!(!root.join("probe-replied").exists());
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    wait_for(cx, window, |air| !air.transitioning());
    fs::remove_file(root.join("hold")).unwrap();
}

#[gpui::test]
fn plugin_settings_everyone_survives_a_reply_sampled_before_exit(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-late-audience");
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    pick(cx, window, "everyone");
    release_sample_after_exit(cx, &root, window);

    let log = root.join("argv.log");
    until(cx, || count(&log, "receive --json") == 2);
    assert_eq!(count(&log, "radio up"), 2);
    assert_eq!(count(&log, "status --receiver-only"), 3);
    assert!(page(cx, window).receiving);
    assert_eq!(page(cx, window).audience, "everyone");
    pick(cx, window, "off");
    wait_for(cx, window, |air| !air.transitioning());
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_folder_edit_ignores_a_reply_sampled_before_exit(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-late-folder");
    fs::remove_file(root.join("probe-replied")).unwrap();
    fs::write(root.join("hold"), "").unwrap();
    let folder = root.join("new");
    confirm_folder(cx, window, &folder);
    release_sample_after_exit(cx, &root, window);

    wait_for(cx, window, |air| {
        air.edit.is_none() && air.queries.configured_dir() == folder.to_str()
    });
    let log = root.join("argv.log");
    assert_eq!(count(&log, "radio up"), 1);
    assert!(!page(cx, window).receiving);
    assert_eq!(count(&log, "status --receiver-only"), 3);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_folder_during_off_teardown_refreshes_on_exit(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-teardown-folder");
    let folder = root.join("new");
    let folder_name = folder.to_str().unwrap();
    confirm_folder(cx, window, &folder);
    wait_for(cx, window, |air| {
        air.edit.is_none() && air.queries.configured_dir() == Some(folder_name)
    });
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    wait_for(cx, window, |air| !air.transitioning());
    assert_eq!(page(cx, window).folder, folder_name);
    assert!(!page(cx, window).receiving);
    assert_eq!(count(&root.join("argv.log"), "radio up"), 1);
    clean_fixture(root);
}

#[gpui::test]
fn plugin_settings_same_audience_during_off_teardown_restarts_receiving(cx: &mut TestAppContext) {
    let (root, window) = hold_radio_exit(cx, "pane-off-teardown-audience");
    pick(cx, window, "everyone");
    wait_for(cx, window, |air| air.edit.is_none());
    fs::remove_file(root.join("hold-radio-exit")).unwrap();
    let log = root.join("argv.log");
    until(cx, || count(&log, "receive --json") == 2);
    assert_eq!(count(&log, "radio up"), 2);
    assert!(page(cx, window).receiving);
    assert_eq!(page(cx, window).audience, "everyone");
    pick(cx, window, "off");
    wait_for(cx, window, |air| !air.transitioning());
    clean_fixture(root);
}
