use super::{counts, frame, list_frame, mounted, wheel, Replay, Slot};
use crate::window::dispatch::test_shell::land;
use flea::protocol::RowFacts;
use gpui::TestAppContext;

#[gpui::test]
fn smooth_motion_rebuilds_slots_when_rail_changes(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "list");
    let before = counts(cx);
    let at = list_frame(&shell, cx).bounds.center();
    let places = shell.read_with(cx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
    places.update(cx, |producer, _| {
        let mut model = producer.model.borrow_mut();
        model.focused = !model.focused;
    });
    wheel(cx, at);
    frame(cx);
    assert!(shell.read_with(cx, |shell, _| {
        shell.slots.motion.replay == Replay::RebuildSlots
    }));
    assert!(counts(cx)[Slot::Rail as usize] > before[Slot::Rail as usize]);
}

#[gpui::test]
fn smooth_motion_rebuilds_slots_when_tab_strip_changes(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "list");
    cx.simulate_keystrokes("t");
    land(
        &shell,
        cx,
        "/files",
        (0..120)
            .map(|i| RowFacts {
                name: format!("row-{i}"),
                ..Default::default()
            })
            .collect(),
        121,
    );
    frame(cx);
    let at = list_frame(&shell, cx).bounds.center();
    let before = counts(cx);
    // Baseline wheel proves plain motion replays cached slots before any strip change.
    wheel(cx, at);
    frame(cx);
    assert!(shell.read_with(cx, |shell, _| {
        shell.slots.motion.replay == Replay::Motion
    }));
    assert_eq!(counts(cx), before);
    let strip = shell.read_with(cx, |shell, _| {
        shell.strip.view.clone().expect("mounted tab strip")
    });
    let expected_focus = strip.read_with(cx, |strip, _| strip.frame.focus);
    let flipped = if expected_focus.is_some() {
        None
    } else {
        Some(0)
    };
    strip.update(cx, |strip, _| {
        strip.frame.focus = flipped;
    });
    wheel(cx, at);
    frame(cx);
    assert!(shell.read_with(cx, |shell, _| {
        shell.slots.motion.replay == Replay::RebuildSlots
    }));
    assert!(counts(cx)
        .into_iter()
        .zip(before)
        .all(|(after, old)| after > old));
    assert_eq!(
        strip.read_with(cx, |strip, _| strip.frame.focus),
        expected_focus
    );
}

#[gpui::test]
fn smooth_motion_rebuilds_slots_when_chrome_probe_changes(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "list");
    let before = counts(cx);
    let at = list_frame(&shell, cx).bounds.center();
    let (path, probe) = shell.read_with(cx, |shell, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap();
        let path = chrome.read_with(cx, |view, _| view.path.clone());
        (path, shell.visual.probe.clone())
    });
    path.update(cx, |view, _| {
        view.probe = Some(probe);
    });
    wheel(cx, at);
    frame(cx);
    assert!(shell.read_with(cx, |shell, _| {
        shell.slots.motion.replay == Replay::RebuildSlots
    }));
    assert!(counts(cx)[Slot::Chrome as usize] > before[Slot::Chrome as usize]);
    assert!(path.read_with(cx, |view, _| view.probe.is_none()));
}
