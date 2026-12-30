use super::{counts, frame, list_frame, mounted, wheel, Replay, Slot};
use crate::window::dispatch::test_shell::land;
use flea::protocol::RowFacts;
use gpui::TestAppContext;

#[gpui::test]
fn smooth_motion_rebuilds_slots_when_rail_changes(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "list");
    let before = counts(&mut cx);
    let at = list_frame(&shell, &mut cx).bounds.center();
    let places = shell.read_with(&cx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
    places.update(&mut cx, |producer, _| {
        let mut model = producer.model.borrow_mut();
        model.focused = !model.focused;
    });
    wheel(&mut cx, at);
    frame(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| {
        shell.slots.motion.replay == Replay::RebuildSlots
    }));
    assert!(counts(&mut cx)[Slot::Rail as usize] > before[Slot::Rail as usize]);
}

#[gpui::test]
fn smooth_motion_rebuilds_slots_when_tab_strip_changes(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "list");
    cx.simulate_keystrokes("t");
    land(
        &shell,
        &mut cx,
        "/files",
        (0..120)
            .map(|i| RowFacts {
                name: format!("row-{i}"),
                ..Default::default()
            })
            .collect(),
        121,
    );
    frame(&mut cx);
    let at = list_frame(&shell, &mut cx).bounds.center();
    let before = counts(&mut cx);
    // Baseline wheel proves plain motion replays cached slots before any strip change.
    wheel(&mut cx, at);
    frame(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| {
        shell.slots.motion.replay == Replay::Motion
    }));
    assert_eq!(counts(&mut cx), before);
    let strip = shell.read_with(&cx, |shell, _| {
        shell.strip.view.clone().expect("mounted tab strip")
    });
    let expected_focus = strip.read_with(&cx, |strip, _| strip.frame.focus);
    let flipped = if expected_focus.is_some() {
        None
    } else {
        Some(0)
    };
    strip.update(&mut cx, |strip, _| {
        strip.frame.focus = flipped;
    });
    wheel(&mut cx, at);
    frame(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| {
        shell.slots.motion.replay == Replay::RebuildSlots
    }));
    assert!(counts(&mut cx)
        .into_iter()
        .zip(before)
        .all(|(after, old)| after > old));
    assert_eq!(
        strip.read_with(&cx, |strip, _| strip.frame.focus),
        expected_focus
    );
}

#[gpui::test]
fn smooth_motion_rebuilds_slots_when_chrome_probe_changes(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "list");
    let before = counts(&mut cx);
    let at = list_frame(&shell, &mut cx).bounds.center();
    let (path, probe) = shell.read_with(&cx, |shell, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap();
        let path = chrome.read_with(cx, |view, _| view.path.clone());
        (path, shell.visual.probe.clone())
    });
    path.update(&mut cx, |view, _| {
        view.probe = Some(probe);
    });
    wheel(&mut cx, at);
    frame(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| {
        shell.slots.motion.replay == Replay::RebuildSlots
    }));
    assert!(counts(&mut cx)[Slot::Chrome as usize] > before[Slot::Chrome as usize]);
    assert!(path.read_with(&cx, |view, _| view.probe.is_none()));
}
