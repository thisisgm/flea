//! A live plugin host answers slower than its declared result refresh interval.
use super::*;

#[gpui::test]
fn idle_palette_asks_a_slow_target_plugin_once(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let root = scratch();
    let (plugin, runtime) = plugin("send-target", &root);
    runtime.shutdown();
    drop(runtime);
    let mut fixture = open(cx, root.clone(), plugin.clone());
    let folder = attach_with(cx, &mut fixture, &root, "send-target", &plugin, |folder| {
        let manifest = folder.join("manifest.json");
        let contents = std::fs::read_to_string(&manifest).unwrap();
        assert!(contents.contains(r#""refreshSec": 10"#));
        std::fs::write(
            manifest,
            contents.replace(r#""refreshSec": 10"#, r#""refreshSec": 1"#),
        )
        .unwrap();

        let script = folder.join("plugin.py");
        let contents = std::fs::read_to_string(&script).unwrap();
        let targets = "        elif operation == \"targets\":";
        assert!(contents.contains(targets));
        std::fs::write(
            script,
            contents.replace(
                targets,
                &format!("{targets}\n            import time\n            time.sleep(1.15)"),
            ),
        )
        .unwrap();
    });
    update(cx, fixture.handle, |shell, window, cx| {
        shell.open_palette(window, cx)
    });
    wait(cx, |_| !receipt(&folder, "targets").is_empty());
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let (held, answered) = update(cx, fixture.handle, |shell, _, cx| {
        (
            shell.palette_menu_held(cx),
            shell
                .menu
                .plugin_runtime
                .targets
                .contains_key(&plugin.manifest.id),
        )
    });
    let count = receipt(&folder, "targets").len();
    stop(cx, &fixture);
    assert!(
        held && answered,
        "the open palette received the plugin's reply"
    );
    assert_eq!(count, 1, "targets requests in 10 seconds");
}
