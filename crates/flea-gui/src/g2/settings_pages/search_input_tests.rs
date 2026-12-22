//! Settings search icon button, immediate typing without a paint barrier, modifier guards, pointer focus and Plugins isolation.
use super::{tests::panel, SettingsView};
use crate::backend::Backend;
use gpui::{point, px, Bounds, Hsla, KeyDownEvent, Keystroke, Modifiers, Pixels, TestAppContext};
use std::cell::RefCell;

struct SearchMark {
    bounds: Bounds<Pixels>,
    ink: Hsla,
}

thread_local! {
    static SEARCH_MARKS: RefCell<Option<Vec<SearchMark>>> = const { RefCell::new(None) };
}

pub(super) fn record_search_mark(key: &str, bounds: Bounds<Pixels>, ink: Hsla) {
    if key == "flea-st1:search" {
        SEARCH_MARKS.with_borrow_mut(|capture| {
            if let Some(marks) = capture {
                marks.push(SearchMark { bounds, ink });
            }
        });
    }
}

fn key_event(key: &str, text: Option<&str>, modifiers: Modifiers) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            key_char: text.map(Into::into),
            modifiers,
            ..Default::default()
        },
        is_held: false,
        prefer_character_input: false,
    }
}

#[gpui::test]
fn typing_immediately_after_slash_and_clear_works_without_intermediate_paint(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.panel.key("/", "/", false);
            view.flush(cx);
            assert!(
                view.editor.drawn.borrow().line.registered.is_none(),
                "precondition: search field has not painted yet"
            );
            for letter in ["t", "h", "u"] {
                let event = key_event(letter, Some(letter), Modifiers::none());
                assert!(view.query_key(&event, window, cx));
            }
            assert_eq!(view.panel.query.as_deref(), Some("thu"));
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.editor.clear();
            view.panel.query_changed(String::new());
            view.flush(cx);
            assert!(view.editor.drawn.borrow().line.registered.is_none());
            let event = key_event("m", Some("m"), Modifiers::none());
            assert!(view.query_key(&event, window, cx));
            assert_eq!(view.panel.query.as_deref(), Some("m"));
        });
    });
}

#[gpui::test]
fn plain_and_shift_keys_type_while_alt_ctrl_and_super_chords_do_not(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_keystrokes("/");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let ctrl_alt = Modifiers {
        control: true,
        alt: true,
        ..Default::default()
    };
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let platform = Modifiers {
        platform: true,
        ..Default::default()
    };
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            assert!(view.query_key(&key_event("a", Some("a"), Modifiers::none()), window, cx));
            assert!(view.query_key(&key_event("A", Some("A"), shift), window, cx));
            // Linux AltGr (ISO_Level3_Shift) arrives with Mod1/alt false and its mapped key_char.
            assert!(view.query_key(&key_event("@", Some("@"), Modifiers::none()), window, cx));
            assert!(view.query_key(&key_event("f", Some("f"), alt), window, cx));
            assert!(view.query_key(&key_event("g", Some("g"), ctrl_alt), window, cx));
            assert!(view.query_key(&key_event("q", Some("q"), ctrl), window, cx));
            assert!(view.query_key(&key_event("s", Some("s"), platform), window, cx));
            assert_eq!(view.panel.query.as_deref(), Some("aA@"));
        });
    });
}

#[gpui::test]
fn header_search_icon_scales_toggles_cleanly_and_field_clicks_restore_focus(
    cx: &mut TestAppContext,
) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = flea::uischema::defaults();
        shell.open_settings(window, cx);
        shell
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let (toggle, base_h) = shell.read_with(cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        let bounds = view
            .probe
            .bounds("search-toggle")
            .expect("header search icon must be drawn");
        let title = view.probe.bounds("title").expect("title must be drawn");
        assert!(bounds.origin.x > title.origin.x + title.size.width);
        (bounds.center(), bounds.size.height)
    });
    // Clicking the toggle opens search and allows immediate typing.
    cx.simulate_click(toggle, Modifiers::none());
    cx.simulate_keystrokes("t h u m b");
    shell.read_with(cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        assert_eq!(panel.query.as_deref(), Some("thumb"));
        assert!(panel.hit_target().is_some());
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // Blur Settings focus, click the field's outer frame (left of the clear button), and assert focus returns before any key.
    let (field_frame, clear) = shell.update_in(cx, |shell, window, cx| {
        window.focus(&shell.focus, cx);
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert!(!view.focus.is_focused(window));
        let field = view.probe.bounds("search-field").unwrap();
        let clear = view.probe.bounds("search-clear").unwrap();
        let frame = point(field.origin.x + px(4.), field.center().y);
        (frame, clear.center())
    });
    cx.simulate_click(field_frame, Modifiers::none());
    shell.update_in(cx, |shell, window, cx| {
        let focus = shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .focus
            .clone();
        assert!(focus.is_focused(window), "field click must focus search");
        window.focus(&shell.focus, cx);
        assert!(!focus.is_focused(window));
    });
    // Blur again, click clear, and assert focus returns immediately and query clears.
    cx.simulate_click(clear, Modifiers::none());
    shell.update_in(cx, |shell, window, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert!(
            view.focus.is_focused(window),
            "clear click must keep search focused"
        );
        assert_eq!(view.panel.query.as_deref(), Some(""));
    });
    // Type, assert the query landed, close via toggle, reopen via toggle: stale query must be gone.
    cx.simulate_keystrokes("f o n t");
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell
                .settings
                .panel
                .as_ref()
                .unwrap()
                .read(cx)
                .panel
                .query
                .as_deref(),
            Some("font")
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let toggle = shell.read_with(cx, |shell, cx| {
        shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .probe
            .bounds("search-toggle")
            .unwrap()
            .center()
    });
    cx.simulate_click(toggle, Modifiers::none());
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.settings.panel.as_ref().unwrap().read(cx).panel.query,
            None
        );
    });
    cx.simulate_click(toggle, Modifiers::none());
    shell.read_with(cx, |shell, cx| {
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert_eq!(view.panel.query.as_deref(), Some(""));
        assert!(view.editor.entry.text.is_empty());
    });
    // Enlarging text scales the search toggle target proportionally.
    shell.update_in(cx, |shell, _, cx| {
        let big = crate::list::Typeface::omarchy_default().at_base(20);
        shell.restyle_settings(&big, cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    shell.read_with(cx, |shell, cx| {
        let scaled_h = shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .read(cx)
            .probe
            .bounds("search-toggle")
            .unwrap()
            .size
            .height;
        assert!(scaled_h > base_h, "toggle target must scale with text size");
    });
}

#[gpui::test]
fn header_search_selection_paints_only_the_icon_in_dark_and_light_themes(cx: &mut TestAppContext) {
    use super::Ink;
    use crate::{palette::Theme, theme_gate::contrast::contrast};

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap();
    for name in ["tokyo-night", "catppuccin-latte"] {
        let theme = Theme::from_text(palettes.get(name).unwrap().as_str().unwrap());
        cx.update(|cx| cx.set_global(theme));
        let (view, cx) = cx.add_window_view(|window, cx| {
            let view = SettingsView::new(panel("{}"), cx);
            window.focus(&view.focus, cx);
            view
        });
        let draw_toggle = |cx: &mut gpui::VisualTestContext, searching| {
            let probe = view.read_with(cx, |view, _| view.probe.clone());
            SEARCH_MARKS.with_borrow_mut(|capture| *capture = Some(Vec::new()));
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let ink = Ink::inherited(&window.text_style(), theme);
                let slot = probe.bounds("search-toggle").unwrap();
                assert!(
                    window.painted_quads().iter().all(|quad| {
                        quad.bounds != slot.scale(window.scale_factor())
                            || quad.background.as_solid().is_none_or(|fill| fill.a == 0.)
                    }),
                    "{name}: unexpected search toggle background (searching={searching})"
                );
                let painted = SEARCH_MARKS
                    .with_borrow_mut(|capture| capture.take().unwrap())
                    .into_iter()
                    .find(|mark| slot.contains(&mark.bounds.center()))
                    .expect("the search toggle paints a magnifying glass")
                    .ink;
                let expected = if searching {
                    ink.foreground
                } else {
                    ink.muted_frame
                };
                assert_eq!(
                    painted, expected,
                    "{name}: search toggle ink (searching={searching})"
                );
                let ratio = contrast(painted, ink.surface);
                assert!(ratio >= 3., "{name}: search icon contrast {ratio:.3}:1");
                ratio
            })
        };
        cx.simulate_keystrokes("/");
        view.read_with(cx, |view, _| {
            assert_eq!(view.panel.query.as_deref(), Some(""))
        });
        let active = draw_toggle(cx, true);
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |view, _| assert!(view.panel.query.is_none()));
        let resting = draw_toggle(cx, false);
        assert!(active > resting, "{name}: active icon must stand out");
        eprintln!("{name} search icon contrast resting={resting:.3}:1 active={active:.3}:1");
    }
}

#[gpui::test]
fn plugins_sync_and_card_takes_text_preserve_settings_search_input(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.launch.settings.data = flea::uischema::defaults();
        shell.open_settings(window, cx);
        shell
    });
    cx.simulate_keystrokes("tab down down enter");
    shell.update_in(cx, |shell, window, cx| {
        shell.sync_settings(window, cx);
        assert_eq!(
            shell
                .settings
                .panel
                .as_ref()
                .unwrap()
                .read(cx)
                .panel
                .section,
            "plugins"
        );
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_keystrokes("/");
    shell.update_in(cx, |shell, window, cx| {
        shell.sync_settings(window, cx);
        let view = shell.settings.panel.as_ref().unwrap().read(cx);
        assert_eq!(view.panel.query.as_deref(), Some(""));
        assert!(view.focus.is_focused(window));
        let plain = key_event("a", Some("a"), Modifiers::none());
        let alt = key_event(
            "f",
            Some("f"),
            Modifiers {
                alt: true,
                ..Default::default()
            },
        );
        assert!(shell.card_takes_text(&plain, window, cx));
        assert!(!shell.card_takes_text(&alt, window, cx));
    });
    cx.simulate_keystrokes("t h u m b");
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell
                .settings
                .panel
                .as_ref()
                .unwrap()
                .read(cx)
                .panel
                .query
                .as_deref(),
            Some("thumb")
        );
    });
    cx.simulate_keystrokes("escape");
    shell.update_in(cx, |shell, window, cx| {
        let plain = key_event("a", Some("a"), Modifiers::none());
        assert!(!shell.card_takes_text(&plain, window, cx));
    });
}

mod hit_targets;
