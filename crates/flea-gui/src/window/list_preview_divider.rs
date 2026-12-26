//! The List splitter's hit zone sits over preview padding, outside the file-drag source.
use super::{
    composition::Geometry,
    list_preview::{saved_percent, stored_width, Drag, DIVIDER_WIDTH},
};
use crate::{list::Palette, state::Shell};
use flea::jsondoc::Json;
use gpui::{
    canvas, div, prelude::*, px, AnyElement, Context, DispatchPhase, Div, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Window,
};

impl Shell {
    pub(crate) fn list_preview_elements(
        &self,
        geometry: &Geometry,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> [Option<AnyElement>; 2] {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let surface = geometry.list_preview.map(|rect| {
            let preview = self
                .selection_preview(0)
                .filter(|view| view.read(cx).visible);
            // The preview draws no ground, so the pane floor under glass is the list ground.
            rect.element()
                .occlude()
                .child(super::glass::Grounds::listing(theme.background))
                .children(preview.map(|view| self.slots.child(view.into())))
                .into_any_element()
        });
        let divider = self
            .list_preview_divider(geometry, palette, theme, cx)
            .map(IntoElement::into_any_element);
        [surface, divider]
    }

    fn list_preview_divider(
        &self,
        geometry: &Geometry,
        palette: Palette,
        theme: crate::palette::Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let rect = geometry.list_preview?;
        let x = geometry.list_preview_edge_x?;
        let shell = cx.entity().downgrade();
        let lit = self.list_preview.hovered
            || self
                .list_preview
                .drag
                .is_some_and(|drag| drag.live_width.is_some());
        Some(
            div()
                .id("list-preview-divider")
                .debug_selector(|| "list-preview-divider".into())
                .absolute()
                .left(px(x))
                .top(px(rect.y))
                .w(px(crate::dual::ZONE))
                .h(px(rect.height))
                .occlude()
                .cursor(gpui::CursorStyle::ResizeLeftRight)
                .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                .on_hover(cx.listener(|shell, hovered: &bool, _, cx| {
                    if shell.list_preview.hovered != *hovered {
                        shell.list_preview.hovered = *hovered;
                        cx.notify();
                    }
                }))
                .child(div().w(px(DIVIDER_WIDTH)).h_full().bg(if lit {
                    palette.accent_frame
                } else {
                    theme.rule(palette.foreground, crate::columns::paint::HAIR)
                }))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            let mover = shell.clone();
                            let releaser = shell.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if phase != DispatchPhase::Capture {
                                    return;
                                }
                                if let Some(shell) = mover
                                    .upgrade()
                                    .filter(|shell| shell.read(cx).list_preview.drag.is_some())
                                {
                                    shell.update(cx, |shell, cx| {
                                        if event.pressed_button == Some(MouseButton::Left) {
                                            shell.list_preview_move(event.position.x.into(), cx);
                                            cx.stop_propagation();
                                        } else {
                                            shell.list_preview_cancel(cx);
                                        }
                                    });
                                }
                            });
                            window.on_mouse_event(
                                move |event: &MouseUpEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture
                                        && event.button == MouseButton::Left
                                        && let Some(shell) = releaser.upgrade().filter(|shell| {
                                            shell.read(cx).list_preview.drag.is_some()
                                        })
                                    {
                                        shell.update(cx, |shell, cx| {
                                            shell.list_preview_end(event.position, window, cx)
                                        });
                                        cx.stop_propagation();
                                    }
                                },
                            );
                        },
                    )
                    .absolute()
                    .size_full(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                        if shell.pointer_input_blocked(event.position, cx) {
                            return;
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                        let Some(rect) = shell.geometry(window).list_preview else {
                            return;
                        };
                        if event.click_count >= 2 {
                            if shell.list_preview.drag.take().is_some() {
                                cx.notify();
                            }
                            if stored_width(&shell.launch.settings.data) != 0. {
                                shell.set_list_preview_width(0, window, cx);
                            }
                        } else {
                            shell.list_preview.drag =
                                Some(Drag::begin(event.position.x.into(), rect.width));
                        }
                    }),
                ),
        )
    }

    fn list_preview_move(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some(drag) = self.list_preview.drag.as_mut() {
            drag.travel_to(x);
            cx.notify();
        }
    }

    fn list_preview_end(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.list_preview.drag.is_none() {
            return;
        }
        self.list_preview_move(at.x.into(), cx);
        let geometry = self.geometry(window);
        let moved = self
            .list_preview
            .drag
            .take()
            .is_some_and(|drag| drag.live_width.is_some());
        if let Some(rect) = geometry.list_preview.filter(|_| moved) {
            let room = geometry.status.width - geometry.panes[0].x;
            self.set_list_preview_width(saved_percent(rect.width, room), window, cx);
        }
        let settled = self.geometry(window);
        self.list_preview.hovered = settled
            .list_preview_edge_x
            .zip(settled.list_preview)
            .is_some_and(|(edge, rect)| {
                (edge..edge + crate::dual::ZONE).contains(&at.x.into())
                    && (rect.y..rect.y + rect.height).contains(&at.y.into())
            });
    }

    pub(crate) fn list_preview_cancel(&mut self, cx: &mut Context<Self>) {
        let dragged = self.list_preview.drag.take().is_some();
        let hovered = std::mem::take(&mut self.list_preview.hovered);
        if dragged || hovered {
            cx.notify();
        }
    }

    fn set_list_preview_width(&mut self, width: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(
            Json::Obj(vec![(
                "preview".into(),
                Json::Obj(vec![("listWidth".into(), Json::Num(width.to_string()))]),
            )]),
            window,
            cx,
        );
    }
}
