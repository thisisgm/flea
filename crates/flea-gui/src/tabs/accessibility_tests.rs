//! TabBar.qml accessibility: tabs are PageTab nodes named by their titles, New tab a Button, both pressable.
use super::{accessibility, bar, Bar, TabState};
use gpui::{accesskit::Action, point, px, size, Bounds, Element, Role};

fn frame(paths: &[&str], current: usize) -> bar::Frame {
    let mut state = TabState::default();
    if paths.len() > 1 {
        state.tabs = Some(super::state::pack(
            paths.iter().map(|path| super::Tab::at(*path)).collect(),
            current,
            None,
        ));
    }
    Bar::new("test").frame(&state, paths[current], "/home/test", "Home")
}

#[test]
fn pb_tabs_tabs_are_named_page_tabs_and_new_tab_is_a_button() {
    let frame = frame(&["/files", "/home/test"], 1);
    let first = accessibility::node(&frame, 0, "New tab");
    assert_eq!(first.role(), Role::Tab);
    assert_eq!(first.label(), Some("files"));
    assert_eq!(first.is_selected(), Some(false));
    assert!(first.supports_action(Action::Click));
    let home = accessibility::node(&frame, 1, "New tab");
    assert_eq!(home.label(), Some("Home"));
    assert_eq!(home.is_selected(), Some(true));
    let add = accessibility::node(&frame, 2, "New tab");
    assert_eq!(add.role(), Role::Button);
    assert_eq!(add.label(), Some("New tab"));
    assert_eq!(add.is_selected(), None);
    assert!(add.supports_action(Action::Click));
}

#[test]
fn pb_tabs_strip_is_an_identified_tab_list() {
    let labels = std::rc::Rc::new(std::cell::RefCell::new(bar::Labels::new(
        crate::list::Typeface::omarchy_default(),
    )));
    let element = bar::StripElement::new(frame(&["/files"], 0), labels);
    assert_eq!(element.a11y_role(), Some(Role::TabList));
    assert!(
        element.id().is_some(),
        "a role reaches the tree only with an id"
    );
}

#[test]
fn pb_tabs_control_boxes_follow_the_painted_slots_and_device_scale() {
    let mut frame = frame(&["/a", "/b"], 0);
    frame.tab_width = 100.;
    frame.slots = vec![1, 0];
    let strip = Bounds::new(point(px(10.), px(27.)), size(px(400.), px(27.)));
    let boxes: Vec<_> = (0..=2)
        .map(|index| frame.control_bounds(strip, index).unwrap())
        .map(|bounds| (f32::from(bounds.left()), f32::from(bounds.size.width)))
        .collect();
    assert_eq!(
        boxes,
        [(124., 100.), (24., 100.), (224., crate::controls::HIT_MIN)]
    );
    assert!(frame.control_bounds(strip, 3).is_none());
    let one = Bounds::new(point(px(14.), px(27.)), size(px(100.), px(27.)));
    for (scale, expected) in [(1., [14., 27., 114., 54.]), (2., [28., 54., 228., 108.])] {
        let rect = accessibility::device_bounds(one, scale, None);
        assert_eq!([rect.x0, rect.y0, rect.x1, rect.y1], expected);
    }
    let mirrored = accessibility::device_bounds(one, 1., Some(px(1000.)));
    assert_eq!(
        [mirrored.x0, mirrored.y0, mirrored.x1, mirrored.y1],
        [886., 27., 986., 54.]
    );
}

#[gpui::test]
fn pb_tabs_a_press_on_each_control_taps_that_tab_or_new_tab(cx: &mut gpui::TestAppContext) {
    use crate::window::dispatch::test_shell::{land, open_root};
    let (shell, mut cx) = open_root(cx, "default");
    let row = flea::protocol::RowFacts {
        name: "a.txt".into(),
        ..Default::default()
    };
    land(&shell, &mut cx, "/files", vec![row], 1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.tab_action("tabNew", window, cx));
            assert!(shell.tab_action("tabNew", window, cx));
        })
    });
    cx.run_until_parked_with_frame();
    let weak = shell.downgrade();
    // (control index, current tab after, tab count after): two tabs by identity, then New tab.
    for (index, current, count) in [(0, 0, 3), (2, 2, 3), (3, 3, 4)] {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let controls = accessibility::Controls::new(weak.clone(), shell)
                    .expect("a strip of three tabs has controls");
                shell.tab_a11y_press(controls.press(index), window, cx);
            })
        });
        cx.run_until_parked();
        shell.read_with(&cx, |shell, _| {
            assert_eq!(shell.strip.tabs[0].count(), count, "control {index}");
            assert_eq!(shell.strip.tabs[0].current(), current, "control {index}");
        });
    }
    // Presses built before a close resolve by identity: control 2's tab sits at 1 once tab 0 closes.
    let stale = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let stale = accessibility::Controls::new(weak.clone(), shell)
                .expect("a strip of four tabs has controls");
            shell.tab_a11y_press(stale.press(0), window, cx);
            stale
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(
                shell.strip.tabs[0].current(),
                0,
                "control 0 before the close"
            );
            assert!(shell.tab_action("tabClose", window, cx));
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.tab_a11y_press(stale.press(2), window, cx)
        })
    });
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert_eq!(shell.strip.tabs[0].count(), 3, "the close took one tab");
        assert_eq!(
            shell.strip.tabs[0].current(),
            1,
            "the stale press follows its tab"
        );
    });
}

#[gpui::test]
fn tab_fill_controls_and_plus_follow_the_mounted_band(cx: &mut gpui::TestAppContext) {
    use crate::{
        backend::Backend,
        ipc::Adapter,
        palette::{color, Theme},
        state::tests::shell_with,
    };

    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            super::join_tests::key(shell, "t", window, cx)
        })
    });
    cx.run_until_parked();
    let dark = "background='#1a1b26'\nforeground='#a9b1d6'\ndark_background='#13141c'";
    let light = "background='#eff1f5'\nforeground='#4c4f69'\ndark_background='#e3e4e8'";
    for (base, height, colors) in [(10, 21., light), (14, 30., dark), (20, 43., light)] {
        cx.update(|window, cx| {
            let theme = Theme::from_text(colors);
            cx.set_global(theme);
            shell.update(cx, |shell, cx| {
                shell.launch.settings.data = flea::jsondoc::parse(&format!(
                    "{{\"display\":{{\"textSize\":{{\"mode\":{base}}}}}}}"
                ))
                .unwrap();
                cx.notify();
            });
            window.refresh();
            window.draw(cx);
            let shell = shell.read(cx);
            let strip = shell.strip.bounds.get().expect("mounted tabs");
            let frame = &shell.strip.snapshot.as_ref().unwrap().frame;
            let tab = frame.control_bounds(strip, frame.current).unwrap();
            let add = frame.control_bounds(strip, frame.labels.len()).unwrap();
            assert_eq!(strip.size.height, px(height));
            assert_eq!(tab.bottom(), strip.bottom());
            assert_eq!(add.size, size(px(crate::controls::HIT_MIN), px(height)));
            let center = strip.top() + strip.size.height / 2.;
            let at = |x| shell.tab_hit(point(x, center));
            assert_eq!(
                at(add.left() - px(1.)),
                bar::Hit::Close(frame.labels.len() - 1)
            );
            assert_eq!(at(add.left()), bar::Hit::New);
            assert_eq!(at(add.right()), bar::Hit::Nothing);
            let reply = shell
                .tab_adapter("Home")
                .call("tabCentre", &["0".into()])
                .unwrap();
            let y: f32 = reply
                .stdout
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            assert_eq!(y, f32::from(center).round());
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let controls =
                crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
            assert!(
                quads.iter().any(|quad| {
                    let b = quad.bounds;
                    b.origin.x.as_f32() == f32::from(tab.left()) * scale
                        && b.size.width.as_f32() == frame.tab_width * scale
                        && b.origin.y.as_f32() == f32::from(strip.top()) * scale
                        && b.size.height.as_f32() == (height - 1.) * scale
                        && quad.background.as_solid() == Some(controls.field)
                }),
                "active fill must stop at the hairline of the {height}px band"
            );
            assert!(quads.iter().any(|q| {
                let b = q.bounds;
                b.origin.x.as_f32() == f32::from(tab.left()) * scale
                    && b.origin.y.as_f32() == f32::from(strip.top()) * scale
                    && b.size.width.as_f32() == 2. * scale
                    && b.size.height.as_f32() == (height - 1.) * scale
                    && q.background.as_solid() == Some(controls.focus)
            }));
            let strokes: Vec<_> = quads
                .iter()
                .filter(|quad| {
                    let b = quad.bounds;
                    b.origin.x.as_f32() >= f32::from(add.left()) * scale
                        && b.right().as_f32() <= f32::from(add.right()) * scale
                        && b.origin.y.as_f32() > f32::from(add.top()) * scale
                        && b.bottom().as_f32() < f32::from(add.bottom()) * scale
                })
                .collect();
            assert_eq!(strokes.len(), 2, "two solid strokes in New tab");
            for stroke in strokes {
                let b = stroke.bounds;
                for edge in [b.left(), b.right(), b.top(), b.bottom()] {
                    assert_eq!(edge.as_f32().fract(), 0.);
                }
                let ink = color(stroke.background.as_solid().unwrap());
                let ground = color(theme.surface);
                assert!(flea::theme::ratio(ink.over(ground).quantized(), ground) >= 3.);
            }
        });
    }
}

#[test]
fn issue_719_tab_elided_strips_bidi_override_controls() {
    use gpui::{AppContext, EmptyView, TestAppContext};

    let recorder = crate::font_gate::receipt::Recorder::new();
    let mut cx = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(recorder.clone())
        .build();
    let handle = cx.add_window(|_, _| EmptyView);
    let labels = bar::Labels::new(crate::list::Typeface::omarchy_default());
    cx.update_window(handle.into(), |_, window, _| {
        for (raw, expected) in [
            ("photo\u{202e}gpj.exe", "photogpj.exe"),
            ("\u{5d0}\u{202e}.mkv", "\u{5d0}\u{2066}.mkv\u{2069}"),
        ] {
            recorder.begin();
            let run = labels.elided(raw, 400., true, window);
            let runs = recorder.finish();
            assert_eq!(run.line().len, expected.len(), "{raw:?}");
            assert!(
                runs.iter().all(|item| !item.text.contains('\u{202e}')),
                "{raw:?} leaked RLO: {runs:?}"
            );
            assert!(
                runs.iter().any(|item| item.text == expected),
                "{raw:?} did not shape {expected:?}: {runs:?}"
            );
        }
    })
    .unwrap();
}
