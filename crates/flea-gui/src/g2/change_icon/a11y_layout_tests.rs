use super::{
    keys,
    tests::{open, window_shell, Fixture},
    Card, Phase,
};
use crate::{palette::Theme, state::Shell};
use flea::ui_logic_file_ops::card;
use gpui::{Bounds, Entity, Pixels, Role, TestAppContext, VisualTestContext};
use std::{
    fs,
    time::{Duration, Instant},
};

fn seeded_folder(root: &Fixture, name: &str, icon: &str) -> String {
    let folder = root.0.join(name);
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join(".directory"),
        format!("[Desktop Entry]\nIcon={icon}\n"),
    )
    .unwrap();
    folder.to_str().unwrap().to_owned()
}

// Deliver non-forcing native frame requests so only window-requested refreshes draw.
fn pump_frames(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..3 {
        cx.simulate_frame_request(gpui::RequestFrameOptions::default());
        cx.run_until_parked();
    }
}

fn wait_until(cx: &mut VisualTestContext, card: &Entity<Card>, pred: impl Fn(&Card) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if card.read_with(cx, |card, _| pred(card)) {
            pump_frames(cx);
            return;
        }
        assert!(Instant::now() < deadline, "waiting for Change Icon state");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn in_view(bounds: Bounds<Pixels>, clip: Bounds<Pixels>, width: f32, height: f32) -> bool {
    bounds.top() >= clip.top() - gpui::px(0.5)
        && bounds.bottom() <= clip.bottom() + gpui::px(0.5)
        && bounds.left() >= clip.left() - gpui::px(0.5)
        && bounds.right() <= clip.right() + gpui::px(0.5)
        && bounds.left() >= gpui::px(-0.5)
        && bounds.bottom() <= gpui::px(height) + gpui::px(0.5)
        && bounds.right() <= gpui::px(width) + gpui::px(0.5)
}

fn focused_apply_border_width(cx: &mut VisualTestContext, theme: Theme) -> f32 {
    cx.update(|window, cx| {
        cx.set_global(theme);
        window.refresh();
    });
    pump_frames(cx);
    let apply = cx.debug_bounds("change-icon-apply").expect("apply drawn");
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let near = |a: f32, b: Pixels| (a / scale - f32::from(b)).abs() < 0.5;
        window
            .painted_quads()
            .iter()
            .filter(|quad| {
                quad.border_widths.top.0 > 0.
                    && near(quad.bounds.origin.x.0, apply.origin.x)
                    && near(quad.bounds.origin.y.0, apply.origin.y)
                    && near(quad.bounds.size.width.0, apply.size.width)
                    && near(quad.bounds.size.height.0, apply.size.height)
            })
            .map(|quad| quad.border_widths.top.0 / scale)
            .max_by(f32::total_cmp)
            .expect("painted apply ring quad")
    })
}

fn assert_all_stops_in_view(
    cx: &mut VisualTestContext,
    card: &Entity<Card>,
    stops: &[(keys::Stop, &'static str)],
    width: f32,
    height: f32,
) {
    for (dir, key) in [("forward", "tab"), ("backward", "shift-tab")] {
        let mut cursor = 0usize;
        for step in 0..stops.len() {
            cx.simulate_keystrokes(key);
            pump_frames(cx);
            cursor = if key == "tab" {
                (cursor + 1) % stops.len()
            } else {
                (cursor + stops.len() - 1) % stops.len()
            };
            let (stop, selector) = stops[cursor];
            let focused = cx.update(|window, cx| card.read(cx).focus.at(stop).is_focused(window));
            assert!(focused, "{dir} step {step} ({selector}) not focused");
            let body = cx.debug_bounds("change-icon-body").expect("body drawn");
            let bounds = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("missing {selector} on {dir} step {step}"));
            assert!(
                in_view(bounds, body, width, height),
                "{dir} step {step} ({selector}) {bounds:?} outside {body:?}"
            );
        }
    }
}

#[gpui::test]
fn change_icon_rendered_a11y_and_monochrome_ring_quads(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let path = seeded_folder(&fixture, "studio", "folder-music");
    let config = fixture.0.join("config");
    let (shell, cx) = window_shell(cx);
    open(cx, &shell, &path, &config);
    let card = shell.read_with(cx, |shell, _| shell.change_icon.clone().unwrap());
    let assert_rendered_a11y = |cx: &mut VisualTestContext, expected: &str| {
        pump_frames(cx);
        cx.update(|window, cx| {
            let card = card.read(cx);
            assert!(card.focus.input.is_focused(window));
            let title = card.catalog.tr("dialogs.change_icon.title");
            let input_label = card.catalog.tr("dialogs.change_icon.input");
            let (dialog, input) = card
                .rendered_a11y
                .borrow()
                .clone()
                .expect("render recorded a11y nodes");
            assert!(dialog.has_id && dialog.role == Some(Role::Dialog));
            assert_eq!(dialog.label.as_deref(), Some(title.as_str()));
            assert!(input.has_id && input.role == Some(Role::TextInput));
            assert_eq!(input.label.as_deref(), Some(input_label.as_str()));
            assert_eq!(input.value.as_deref(), Some(expected));
            assert!(input.can_focus);
        });
    };
    assert_rendered_a11y(cx, "folder-music");
    cx.simulate_keystrokes("tab");
    pump_frames(cx);
    assert!(!cx.update(|window, cx| card.read(cx).focus.input.is_focused(window)));
    cx.simulate_keystrokes("shift-tab");
    assert_rendered_a11y(cx, "folder-music");
    let star_center = cx
        .debug_bounds("change-icon-preset-6")
        .expect("star preset drawn")
        .center();
    cx.simulate_mouse_down(
        star_center,
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        star_center,
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    assert_rendered_a11y(cx, "star");

    // Focus Apply and verify the painted ring quad widens to card::RING only when accent == fg.
    cx.simulate_keystrokes("shift-tab");
    pump_frames(cx);
    assert!(cx.update(|window, cx| card.read(cx).focus.at(keys::Stop::Apply).is_focused(window)));
    let mut mono = Theme::default();
    mono.accent = mono.foreground;
    mono.accent_frame = mono.foreground;
    let mono_ring = focused_apply_border_width(cx, mono);
    assert!(
        (mono_ring - card::RING).abs() < 0.2,
        "monochrome Apply ring was {mono_ring}, expected {}",
        card::RING
    );
    let mut distinct = mono;
    distinct.accent = distinct.urgent;
    distinct.accent_frame = distinct.urgent;
    assert_ne!(distinct.accent_frame, distinct.foreground);
    let distinct_ring = focused_apply_border_width(cx, distinct);
    assert!(
        (distinct_ring - card::BORDER).abs() < 0.2,
        "distinct Apply ring was {distinct_ring}, expected {}",
        card::BORDER
    );
}

#[gpui::test]
fn change_icon_short_window_size_20_reveals_all_stops_and_real_save_errors(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new();
    let path = seeded_folder(&fixture, "compact", "folder-music");
    let config = fixture.0.join("config");
    let (shell, cx) = window_shell(cx);
    cx.simulate_resize(gpui::size(gpui::px(480.), gpui::px(320.)));
    open(cx, &shell, &path, &config);
    let card = shell.read_with(cx, |shell, _| shell.change_icon.clone().unwrap());
    card.update(cx, |card, cx| {
        card.typeface = card.typeface.clone().at_base(20);
        cx.notify();
    });
    pump_frames(cx);
    let folder_stops = [
        (keys::Stop::Input, "change-icon-input"),
        (keys::Stop::Preset(0), "change-icon-preset-0"),
        (keys::Stop::Preset(1), "change-icon-preset-1"),
        (keys::Stop::Preset(2), "change-icon-preset-2"),
        (keys::Stop::Preset(3), "change-icon-preset-3"),
        (keys::Stop::Preset(4), "change-icon-preset-4"),
        (keys::Stop::Preset(5), "change-icon-preset-5"),
        (keys::Stop::Preset(6), "change-icon-preset-6"),
        (keys::Stop::Preset(7), "change-icon-preset-7"),
        (keys::Stop::Directory, "change-icon-directory"),
        (keys::Stop::Reset, "change-icon-reset"),
        (keys::Stop::Cancel, "change-icon-cancel"),
        (keys::Stop::Apply, "change-icon-apply"),
    ];
    assert_all_stops_in_view(cx, &card, &folder_stops, 480., 320.);

    // Block the config path with a regular file so real save() fails for Enter and Apply.
    fs::write(&config, "not-a-directory").unwrap();
    cx.simulate_keystrokes("enter");
    wait_until(cx, &card, |c| {
        c.phase == Phase::Failed && !c.error.is_empty()
    });
    let apply_focused =
        cx.update(|window, cx| card.read(cx).focus.at(keys::Stop::Apply).is_focused(window));
    assert!(apply_focused, "failed Enter save should focus retry Apply");
    let body = cx.debug_bounds("change-icon-body").expect("body drawn");
    let apply = cx.debug_bounds("change-icon-apply").expect("apply drawn");
    let error = cx.debug_bounds("change-icon-error").expect("error drawn");
    assert!(in_view(apply, body, 480., 320.));
    assert!(error.bottom() >= body.top() && error.top() <= body.bottom());

    // Clear prior error so the retry wait proves Enter on Apply ran a second real save().
    card.update(cx, |card, _| card.error.clear());
    cx.simulate_keystrokes("enter");
    wait_until(cx, &card, |c| {
        c.phase == Phase::Failed && !c.error.is_empty()
    });
    let body = cx.debug_bounds("change-icon-body").expect("body drawn");
    let apply = cx.debug_bounds("change-icon-apply").expect("apply drawn");
    assert!(in_view(apply, body, 480., 320.));

    // Tab back to Input and verify all stops remain reachable in the real Failed state.
    cx.simulate_keystrokes("tab");
    pump_frames(cx);
    assert!(cx.update(|window, cx| card.read(cx).focus.input.is_focused(window)));
    let body = cx.debug_bounds("change-icon-body").expect("body drawn");
    let input = cx.debug_bounds("change-icon-input").expect("input drawn");
    assert!(in_view(input, body, 480., 320.));
    assert_all_stops_in_view(cx, &card, &folder_stops, 480., 320.);
}

#[gpui::test]
fn change_icon_file_multiline_error_reveals_every_preset_at_size_20(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let file = fixture.0.join("notes.txt");
    fs::write(&file, "hello").unwrap();
    let (shell, cx) = window_shell(cx);
    cx.simulate_resize(gpui::size(gpui::px(480.), gpui::px(320.)));
    let err = (0..12)
        .map(|i| format!("save blocked line {i}: read-only config path"))
        .collect::<Vec<_>>()
        .join("\n");
    let path = file.to_str().unwrap().to_owned();
    cx.update(|window, cx| {
        shell.update(cx, |shell: &mut Shell, cx| {
            shell.open_icon_editor(path.clone(), Err(err), window, cx);
        });
    });
    let card = shell.read_with(cx, |shell, _| shell.change_icon.clone().unwrap());
    wait_until(cx, &card, |c| c.phase == Phase::Ready);
    card.update(cx, |card, cx| {
        card.typeface = card.typeface.clone().at_base(20);
        cx.notify();
    });
    pump_frames(cx);
    assert_eq!(card.read_with(cx, |card, _| card.directory), None);
    cx.simulate_keystrokes("tab space shift-tab enter");
    wait_until(cx, &card, |c| {
        c.phase == Phase::Failed && !c.error.is_empty()
    });
    cx.simulate_keystrokes("tab");
    pump_frames(cx);
    let file_stops = [
        (keys::Stop::Input, "change-icon-input"),
        (keys::Stop::Preset(0), "change-icon-preset-0"),
        (keys::Stop::Preset(1), "change-icon-preset-1"),
        (keys::Stop::Preset(2), "change-icon-preset-2"),
        (keys::Stop::Preset(3), "change-icon-preset-3"),
        (keys::Stop::Preset(4), "change-icon-preset-4"),
        (keys::Stop::Preset(5), "change-icon-preset-5"),
        (keys::Stop::Preset(6), "change-icon-preset-6"),
        (keys::Stop::Preset(7), "change-icon-preset-7"),
        (keys::Stop::Reset, "change-icon-reset"),
        (keys::Stop::Cancel, "change-icon-cancel"),
        (keys::Stop::Apply, "change-icon-apply"),
    ];
    assert_all_stops_in_view(cx, &card, &file_stops, 480., 320.);
}
