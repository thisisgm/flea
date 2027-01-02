use crate::{navigation::watch::Front, state::Shell};
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn subscribe_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.subscribe_blur(window, cx);
        let mut front = Front::default();
        front.turn(window.is_window_active());
        let rail = self.dual_focus.rail.clone();
        cx.on_focus_out(&rail, window, |shell, _, _, _| shell.keep_rail_keyboard())
            .detach();
        cx.observe_window_visibility(window, |shell, visibility, window, cx| {
            if visibility.is_visible() {
                shell.watch_seen(false, window, cx);
            }
        })
        .detach();
        cx.observe_window_activation(window, move |shell, window, cx| {
            shell.plugin_rail_focus(window.is_window_active(), cx);
            if shell.properties.is_some() || shell.open_with.is_some() {
                cx.notify();
            }
            // A hidden window draws no frame, and focus out is only reported by one.
            if !window.is_window_active() {
                shell.keep_rail_keyboard();
            }
            if front.turn(window.is_window_active()) {
                if shell.settings.sheet.is_some() {
                    shell.resample_shortcuts(window, cx);
                }
                shell.window_returned(window, cx);
                if let Some(join) = &shell.rail {
                    join.devices
                        .update(cx, |source, cx| source.on_window_activated(cx));
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::g2::open_with_properties::{openwith::Stop, tests::open_with};
    use crate::presentation::frame_gate;
    use crate::state::Shell;
    use crate::window::dispatch::test_shell::{land, open_root};
    use flea::{jsondoc, protocol::RowFacts, ui_logic_file_ops::card::ButtonState};
    use gpui::{Entity, TestAppContext, VisualTestContext};

    fn assert_focus_restored(
        shell: &Entity<Shell>,
        cx: &mut VisualTestContext,
        button: &'static str,
        assert_stop: impl Fn(&mut VisualTestContext),
    ) {
        let assert_paint = |cx: &mut VisualTestContext, focused| {
            let (scale, quads) = frame_gate::capture(cx);
            let bounds = cx.debug_bounds(button).unwrap();
            let corner = shell.read_with(cx, |shell, _| shell.corner);
            let paint = cx.update(|window, cx| {
                let theme = cx
                    .try_global::<crate::palette::Theme>()
                    .copied()
                    .unwrap_or_default();
                let colors = crate::list::Palette::inherited(&window.text_style(), theme).controls;
                crate::controls::button_paint(
                    colors,
                    ButtonState {
                        primary: true,
                        focused,
                        ..Default::default()
                    },
                )
            });
            frame_gate::assert_button(button, &quads, bounds.scale(scale), scale, corner, &paint);
            assert_stop(cx);
            bounds
        };
        let active = assert_paint(cx, true);
        cx.deactivate_window();
        assert_eq!(assert_paint(cx, false), active);
        cx.update(|window, _| window.activate_window());
        assert_eq!(assert_paint(cx, true), active);
    }

    #[gpui::test]
    fn inactive_properties_hides_focus_and_restores_close(cx: &mut TestAppContext) {
        let (shell, mut cx) = open_root(cx, "default");
        land(
            &shell,
            &mut cx,
            "/files",
            vec![RowFacts {
                name: "notes.txt".into(),
                kind: "File".into(),
                mode: 0o100644,
                ..Default::default()
            }],
            1,
        );
        shell.update_in(&mut cx, |shell, window, cx| {
            window.activate_window();
            assert!(shell.properties_listing(window, cx));
            let ack = jsondoc::parse(&format!(
                r#"{{"op":"snapshot","id":{},"ok":true}}"#,
                shell.menu.sequence
            ))
            .unwrap();
            shell.properties_reply(0, &ack, window, cx);
            let reply = jsondoc::parse(&format!(
                r#"{{"op":"properties","id":{},"ok":true,"path":"/files/notes.txt","bytes":99}}"#,
                shell.menu.sequence
            ))
            .unwrap();
            shell.properties_reply(0, &reply, window, cx);
        });
        assert_focus_restored(&shell, &mut cx, "op3-button-0", |cx| {
            shell.read_with(cx, |shell, _| {
                let open = shell.properties.as_ref().unwrap();
                assert!(open.ready());
                assert_eq!(
                    open.card()
                        .card(&shell.locale.catalog)
                        .focused_button()
                        .unwrap()
                        .label,
                    "Close"
                );
            });
        });
    }

    #[gpui::test]
    fn inactive_open_with_hides_focus_and_restores_open(cx: &mut TestAppContext) {
        let (shell, mut cx) = open_root(cx, "default");
        shell.update_in(&mut cx, |shell, window, cx| {
            window.activate_window();
            let mut card = open_with();
            card.focus = Stop::Open;
            shell.open_with = Some(crate::window::open_with::Open {
                side: 0,
                id: 4,
                card,
                frame: Default::default(),
                initial: crate::g2::open_with_properties::initial::Initial::at(
                    cx.background_executor().now(),
                ),
            });
            cx.notify();
        });
        assert_focus_restored(&shell, &mut cx, "op3-button-1", |cx| {
            assert_eq!(
                shell.read_with(cx, |shell, _| shell.open_with.as_ref().unwrap().card.focus),
                Stop::Open
            );
        });
    }
}
