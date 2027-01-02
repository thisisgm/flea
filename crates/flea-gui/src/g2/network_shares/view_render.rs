//! The card takes pointer and keyboard input only while open.
use super::{dialog::Focus, drawing::NetworkElement, view::NetworkView};
use gpui::{div, prelude::*, px, Context, MouseButton, Render, Window};

impl Render for NetworkView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.activation.get_or_insert_with(|| {
            cx.observe_window_activation(window, |view, window, cx| {
                if !window.is_window_active() && view.model.reveal {
                    view.pressed = None;
                    view.reveal_held(false, cx);
                } else {
                    view.paint_changed(cx);
                }
            })
        });
        let room = crate::window::title_band::room(window, cx);
        let dimensions = (f32::from(room.width), f32::from(room.height));
        // A standalone card without an installed Flea face uses the 14 px board.
        let scale = cx.try_global::<crate::list::Typeface>().map_or(1., |_| {
            f32::from(crate::list::Typeface::for_window(window, cx).body) / 14.
        });
        if dimensions != self.dimensions || scale != self.scale {
            self.scale = scale;
            self.dimensions = dimensions;
            self.fit_focus();
            self.revision += 1;
        }
        let root = div()
            .id("g2-pl2-network")
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(|view, event: &gpui::KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" && view.model.reveal {
                    view.reveal_held(false, cx);
                }
            }));
        if !self.model.opened {
            return root;
        }
        self.sync_drawn(window);
        let description = self.dialog_description();
        let root = root.when(self.model.opened, |root| {
            crate::accessibility::dialog(root, self.dialog_title().to_owned(), description)
        });
        let input = div()
            .debug_selector(|| "network-motion".into())
            .size_full()
            .relative()
            .child(NetworkElement(cx.entity()))
            .when(self.model.opened, |input| {
                input
                    .children(self.accessible_controls(window, cx))
                    .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, _, cx| {
                        cx.stop_propagation();
                        let height = this.body_height(this.dimensions.1);
                        let delta = event.delta.pixel_delta(
                            px(37. * this.scale),
                            gpui::size(px(this.dimensions.0), px(height)),
                        );
                        this.scroll =
                            (this.scroll - f32::from(delta.y)).clamp(0., this.scroll_limit(height));
                        this.hand_scrolled = true;
                        this.changed(cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let drawn = this.drawn.borrow();
                            let (x, y) = (
                                f32::from(event.position.x) - drawn.origin.0,
                                f32::from(event.position.y) - drawn.origin.1,
                            );
                            let outside = !drawn.card.is_some_and(|r| r.contains(x, y));
                            drop(drawn);
                            if outside {
                                this.close(cx);
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                        if this.text_drag(event.position, cx) || this.bar_move(event, cx) {
                            return;
                        }
                        let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
                        let drawn = this.drawn.borrow();
                        let hover = drawn
                            .hits
                            .iter()
                            .rev()
                            .find(|(_, rect)| rect.contains(x - drawn.origin.0, y - drawn.origin.1))
                            .map(|(focus, _)| *focus);
                        drop(drawn);
                        if hover != this.hovered {
                            this.hovered = hover;
                            this.paint_changed(cx);
                        } else {
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if this.bar_press(event.position, cx) {
                                return;
                            }
                            let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
                            let drawn = this.drawn.borrow();
                            let (x, y) = (x - drawn.origin.0, y - drawn.origin.1);
                            let focus = drawn
                                .hits
                                .iter()
                                .rev()
                                .find(|(_, rect)| rect.contains(x, y))
                                .map(|(focus, _)| *focus);
                            let outside = !drawn.card.is_some_and(|r| r.contains(x, y));
                            drop(drawn);
                            if outside {
                                this.close(cx);
                                return;
                            }
                            if focus.is_some_and(|focus| {
                                let clicks = event.click_count;
                                this.text_down(
                                    focus,
                                    event.position,
                                    (event.modifiers.shift, clicks),
                                    cx,
                                )
                            }) {
                                this.pressed = None;
                                return;
                            }
                            this.pressed = focus;
                            if focus == Some(super::dialog::Focus::Eye) {
                                this.reveal_held(true, cx);
                            }
                            this.paint_changed(cx);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                            if this.drawn.borrow_mut().bar.release()
                                || this.selecting.take().is_some()
                            {
                                this.paint_changed(cx);
                                return;
                            }
                            let drawn = this.drawn.borrow();
                            let (x, y) = (
                                f32::from(event.position.x) - drawn.origin.0,
                                f32::from(event.position.y) - drawn.origin.1,
                            );
                            let focus = drawn
                                .hits
                                .iter()
                                .rev()
                                .find(|(_, rect)| rect.contains(x, y))
                                .map(|(focus, _)| *focus);
                            drop(drawn);
                            this.reveal_held(false, cx);
                            if let Some(focus) = focus.filter(|f| Some(*f) == this.pressed.take()) {
                                this.pointer_activate(focus, cx);
                            }
                            this.pressed = None;
                            this.paint_changed(cx);
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.pressed = None;
                            this.selecting = None;
                            this.drawn.borrow_mut().bar.release();
                            this.reveal_held(false, cx);
                        }),
                    )
            });
        root.child(crate::g2::file_ops::view::scrim(
            &self.palette,
            self.cards_below,
            input,
        ))
    }
}

impl NetworkView {
    /// Refreshes hit-test and control geometry before `accessible_controls` so tooltips and a11y nodes never lag a frame on open, scroll, or resize.
    fn sync_drawn(&self, window: &Window) {
        let mut drawn = self.drawn.borrow_mut();
        if drawn.revision != self.revision
            || drawn.card.is_none()
            || drawn.built_size != self.dimensions
        {
            let bar = drawn.bar;
            let offset = drawn.offset;
            *drawn =
                super::drawing::Drawn::build(self, self.dimensions.0, self.dimensions.1, window);
            drawn.built_size = self.dimensions;
            drawn.layout_bar(self, bar);
            drawn.origin.0 += offset.0;
            drawn.origin.1 += offset.1;
            drawn.offset = offset;
        }
    }

    pub(super) fn dialog_title(&self) -> &str {
        if self.model.failed_connect {
            &self.words.failed_title
        } else if self.model.retry {
            &self.words.retry_title
        } else {
            &self.words.title
        }
    }

    pub(super) fn dialog_description(&self) -> String {
        let status = self.model.status.map(|key| self.catalog.tr(key));
        crate::accessibility::join_parts([
            status.as_deref().unwrap_or(""),
            self.model.detail.as_str(),
        ])
    }

    pub(super) fn action_label(&self) -> &str {
        let d = &self.model;
        let w = &self.words;
        if d.committed {
            &w.close
        } else if d.saving {
            &w.saving
        } else if d.connecting {
            &w.connecting
        } else if d.retry {
            &w.retry
        } else {
            &w.connect
        }
    }

    pub(super) fn accessible_controls(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<gpui::Stateful<gpui::Div>> {
        use flea::ui_logic_network_shares::form::Protocol;
        use gpui::accesskit::{Action, Toggled};

        let d = &self.model;
        let w = &self.words;
        let owner = cx.entity().downgrade();
        d.accessible_stops()
            .enumerate()
            .map(|(index, focus)| {
                let active = d.focus == focus;
                let field = match focus {
                    Focus::Label => Some(&w.fields[0]),
                    Focus::Host => Some(&w.fields[1]),
                    Focus::Port => Some(&w.fields[2]),
                    Focus::Path => Some(match d.form.protocol {
                        Protocol::Nfs => &w.export,
                        Protocol::Smb => &w.fields[3],
                        _ => &w.path,
                    }),
                    Focus::Domain => Some(&w.fields[4]),
                    Focus::User => Some(&w.fields[5]),
                    Focus::Password => Some(&w.fields[6]),
                    _ => None,
                };
                if let Some(label) = field {
                    let owns_entry = focus != Focus::Password && self.input_owner == Some(focus);
                    // The fields share one entry, so the owner is named by its session.
                    let id: gpui::ElementId = if owns_entry {
                        ("network-entry", self.input.generation).into()
                    } else {
                        ("network-input", index).into()
                    };
                    let mut field = crate::controls::input_label(id, label.clone(), active);
                    let drawn = self.drawn.borrow();
                    if let Some((_, rect)) = drawn.hits.iter().find(|(key, _)| *key == focus) {
                        field = field
                            .left(px(drawn.origin.0 - drawn.offset.0 + rect.x))
                            .top(px(drawn.origin.1 - drawn.offset.1 + rect.y))
                            .w(px(rect.w))
                            .h(px(rect.h));
                    }
                    if focus == Focus::Password {
                        return field.role(gpui::Role::PasswordInput);
                    }
                    if window.is_a11y_active() && active && owns_entry && !d.busy() && !d.committed
                    {
                        return crate::accessibility::text::bind(
                            field,
                            &self.input,
                            &cx.entity(),
                            |view, request, cx| {
                                if !request.apply(&mut view.input) {
                                    return false;
                                }
                                // The card keeps its drawing until the view's revision moves.
                                if request.selecting() {
                                    view.paint_changed(cx);
                                }
                                true
                            },
                        );
                    }
                    return field;
                }
                let mut control = div().id(("network-action", index)).absolute().size_0();
                let enabled = !d.saving && (!d.connecting || focus == Focus::Cancel);
                let button = |control, label: &str, selected| {
                    crate::accessibility::button(control, label.to_owned(), selected, enabled)
                };
                let control = match focus {
                    Focus::Protocol(index) => button(
                        control,
                        &w.protocols[index],
                        Some(index == d.form.protocol as usize),
                    ),
                    Focus::Eye => {
                        let drawn = self.drawn.borrow();
                        let rect = drawn
                            .hits
                            .iter()
                            .find(|(key, _)| *key == Focus::Eye)
                            .map(|(_, rect)| *rect)
                            .filter(|rect| {
                                drawn.body().is_none_or(|body| {
                                    rect.y < body.y + body.h && rect.y + rect.h > body.y
                                })
                            });
                        if let Some(rect) = rect {
                            control = control
                                .left(px(drawn.origin.0 - drawn.offset.0 + rect.x))
                                .top(px(drawn.origin.1 - drawn.offset.1 + rect.y))
                                .w(px(rect.w))
                                .h(px(rect.h));
                        }
                        drop(drawn);
                        let control = button(control, &w.show_password, None);
                        if rect.is_some() && enabled {
                            crate::controls::tooltip(control, w.show_password.clone())
                        } else {
                            control
                        }
                    }
                    Focus::Discover => button(control, &w.discover, None),
                    Focus::Cancel => button(control, &w.cancel, None),
                    Focus::Connect => button(control, self.action_label(), None),
                    Focus::Remember | Focus::Tls => {
                        let (label, checked) = if focus == Focus::Tls {
                            (&w.tls, d.form.tls)
                        } else {
                            (&w.remember, d.remember)
                        };
                        crate::accessibility::checkbox(
                            control,
                            label.clone(),
                            if checked {
                                Toggled::True
                            } else {
                                Toggled::False
                            },
                            enabled,
                        )
                    }
                    _ => unreachable!("the focus order contains only fields and actions"),
                };
                control.when(enabled, |control| {
                    let owner = owner.clone();
                    control
                        .when(active, |control| control.aria_active_descendant())
                        .on_a11y_action(Action::Click, move |_, _, cx| {
                            let _ =
                                owner.update(cx, |view, cx| view.accessible_activate(focus, cx));
                        })
                })
            })
            .collect()
    }
}
