//! Deterministic painted-metadata work gate.
use super::*;

#[test]
fn m9_perf_cached_frames_reuse_painted_snapshots() {
    let mut context = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(gpui_platform::current_platform(true).text_system())
        .build();
    let (shell, mut cx, _requests) = mount(&mut context, 2000);
    for action in ["key", "scroll", "grid", "columns", "list", "navigate"] {
        sample(&shell, &mut cx, 120, 2000, action, 0, 0);
    }
    scrolling(&shell, &mut cx, 120, 2000, 0, 0);
    loading(&shell, &mut cx);
    assert_cached_frames(&shell, &mut cx);
    edit(&shell, &mut cx, |shell, window, cx| shell.close(window, cx));
}

#[test]
fn m9_perf_cached_frames_start_without_input() {
    let mut context = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(gpui_platform::current_platform(true).text_system())
        .build();
    let (shell, mut cx, _requests) = mount(&mut context, 2000);
    assert!(
        cx.update(|window, _| window.is_window_active()),
        "frame fixture must be active without input"
    );
    loading(&shell, &mut cx);
    assert_cached_frames(&shell, &mut cx);
    edit(&shell, &mut cx, |shell, window, cx| shell.close(window, cx));
}

#[test]
fn m9_perf_cached_frames_reuse_the_pane_while_jobs_animate() {
    let mut context = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(gpui_platform::current_platform(true).text_system())
        .build();
    let (shell, mut cx, _requests) = mount(&mut context, 2000);
    edit(&shell, &mut cx, |shell, window, cx| {
        let overlay = shell.operation_overlay(0, window, cx).unwrap();
        overlay.update(cx, |overlay, cx| {
            for id in 1..=6 {
                let line = format!(
                    r#"{{"t":"job","job":{{"id":{id},"kind":"copy","head":"Copying","file":"a","done":1,"total":9,"state":"running","output":[]}},"unfinished":{id}}}"#
                );
                assert!(overlay.line(&line, cx));
            }
        });
        shell.show_operation(&overlay, cx);
    });
    // Present the operation state and its progress hold before measuring animation.
    callback(&mut cx, Duration::ZERO);
    callback(
        &mut cx,
        Duration::from_millis(crate::pane::swap::HOLD_MS + 1),
    );
    assert!(cx.debug_bounds("op1-job-6-mark").is_some());
    cx.update(|window, cx| {
        cx.set_reduce_motion(false);
        window.refresh();
    });
    callback(&mut cx, Duration::ZERO);
    cx.update(|window, cx| {
        let (targets, _) = crate::feedback::spinner::pending_frame(window, cx);
        assert_eq!(
            targets.len(),
            1,
            "the visible Jobs card drives the measured frames"
        );
    });
    assert_cached_frames(&shell, &mut cx);
    edit(&shell, &mut cx, |shell, window, cx| shell.close(window, cx));
}

fn assert_cached_frames(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let before = snapshot(shell, cx);
    assert!(
        before[3] > 0,
        "gate requires actual painted feedback metadata"
    );
    for _ in 0..60 {
        callback(cx, Duration::from_nanos(1_000_000_000 / 120));
    }
    let after = snapshot(shell, cx);
    assert_eq!(
        after[0] - before[0],
        60,
        "gate must exercise real animated Root frames"
    );
    assert_eq!(
        after[1] - before[1],
        0,
        "cached frames must not rebuild Shell"
    );
    assert_eq!(
        after[2] - before[2],
        0,
        "cached frames must not lay out List again"
    );
    assert_eq!(
        after[3] - before[3],
        0,
        "unchanged painted List snapshot must be reused"
    );
}
