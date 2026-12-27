//! The Trash strip, the column header and the empty-state line, laid out by the boards' numbers.
use super::board::Glyph;
use super::controls::track;
use super::glyph::GlyphBox;
use super::pane::TrashPane;
use crate::window::glass::producers::{backdrop, text_ink, Producer};
use flea::ui_logic_trash_browser::words;
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, ScrollEvent, SharedString, Window,
};

impl TrashPane {
    /// Empty Trash holds Trash's keys while live. Strip focus can outlast the button.
    pub fn on_empty(&self) -> bool {
        self.host.view.strip_focus && !self.restore.focused && self.empty_available()
    }

    /// Empty Trash uses the focused plate while it holds keyboard focus.
    pub fn empty_focused(&self) -> bool {
        self.on_empty() && !self.keys_away
    }

    fn chrome_button(
        &self,
        glyph: Glyph,
        enabled: bool,
        id: &'static str,
        label: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = self.paint.borrow().ink;
        let board = self.board();
        let mark = GlyphBox {
            glyph,
            side: board.cbtn_glyph,
            ink: text_ink(
                if enabled {
                    ink.foreground
                } else {
                    ink.controls.disabled_ink
                },
                window,
                cx,
            ),
        };
        #[cfg(test)]
        super::paint_tests::record_ink(id, mark.ink);
        let button = crate::accessibility::button(
            div().id(id).debug_selector(|| id.into()),
            label,
            None,
            enabled,
        )
        .w(px(board.cbtn_w))
        .h(px(board.strip_h))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
        .child(track(&self.controls, id));
        if enabled {
            crate::controls::toolbar(button, ink.controls)
                .on_click(cx.listener(|pane, _, _, cx| pane.back_pressed(cx)))
                .into_any_element()
        } else {
            button.into_any_element()
        }
    }

    fn strip(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = self.paint.borrow().ink;
        let catalog = &self.catalog;
        let look = self.button_look(window, cx);
        let foreground = text_ink(ink.foreground, window, cx);
        #[cfg(test)]
        super::paint_tests::record_ink("toolbar", foreground);
        let board = self.board();
        let paint = self.paint.borrow();
        let count: SharedString = words::strip_count(catalog, paint.total, paint.bytes).into();
        let label: SharedString = catalog.tr("trash.empty_action").into();
        let mut button = self
            .strip_button(
                "trash-empty",
                label,
                look,
                window.is_window_active() && self.empty_focused(),
            )
            .child(track(&self.controls, "trash-empty"))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|pane, _: &MouseUpEvent, _, cx| {
                    pane.button.pressed = false;
                    cx.notify();
                }),
            )
            .on_hover(cx.listener(|pane, hovered: &bool, _, cx| {
                pane.button.hover = *hovered;
                cx.notify();
            }));
        if self.empty_available() {
            button = button
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|pane, _: &MouseDownEvent, _, cx| {
                        pane.button.pressed = true;
                        cx.notify();
                    }),
                )
                .on_click(cx.listener(|pane, _, _, cx| {
                    pane.button.pressed = false;
                    pane.empty_pressed(cx);
                }));
        }
        div()
            .h(px(board.strip_h))
            .flex_none()
            .relative()
            .child(self.strip_ground(ink.surface, window, cx))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .px(px(board.pad_x))
                    .gap(px(board.gap))
                    .border_b_1()
                    .border_color(ink.hair())
                    .text_size(board.caption)
                    .text_color(foreground)
                    .child(self.chrome_button(
                        Glyph::Back,
                        true,
                        "trash-back",
                        catalog.tr("keys.action.historyBack"),
                        window,
                        cx,
                    ))
                    .child(self.chrome_button(
                        Glyph::Up,
                        false,
                        "trash-up",
                        catalog.tr("keys.action.parent"),
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_none()
                            .child(SharedString::from(catalog.tr("trash.title"))),
                    )
                    .child(div().flex_1().min_w(px(0.)).truncate().child(count))
                    .when(self.restore.visible, |bar| {
                        bar.child(self.restore_button(window, cx))
                    })
                    .child(button),
            )
            .into_any_element()
    }

    fn header(&self, window: &Window, cx: &App) -> AnyElement {
        let ink = self.paint.borrow().ink;
        let metadata = text_ink(ink.metadata, window, cx);
        let board = self.board();
        let label =
            crate::palette::header_ink(ink.background, ink.foreground, metadata, board.header_h);
        #[cfg(test)]
        super::paint_tests::record_ink("header", label);
        let tr = |key: &str| SharedString::from(self.catalog.tr(key));
        let deleted = SharedString::from(crate::navigation::sort::title(
            &self.catalog.tr("trash.header.deleted"),
            true,
        ));
        div()
            .debug_selector(|| "trash-header".into())
            .h(px(board.header_h))
            .flex_none()
            .relative()
            .child(backdrop(Producer::Listing, ink.background))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .bg(ink.foreground.opacity(crate::list::NORMAL)),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(board.gap))
                    .px(px(board.pad_x))
                    .text_size(board.caption)
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(label)
                    .border_b_1()
                    .border_color(ink.hair())
                    // Name stands above the marks, as every folder's header sets it.
                    .child(
                        div()
                            .debug_selector(|| "trash-header-name".into())
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .child(tr("trash.header.name")),
                    )
                    .child(
                        div()
                            .w(px(board.location_w))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .child(tr("trash.header.location")),
                    )
                    .child(
                        div()
                            .w(px(board.deleted_w))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .child(deleted),
                    ),
            )
            .into_any_element()
    }

    /// The header's bare labels for the IPC describe, before the sort mark.
    pub fn header_labels(&self) -> [String; 3] {
        [
            "trash.header.name",
            "trash.header.location",
            "trash.header.deleted",
        ]
        .map(|key| self.catalog.tr(key))
    }

    /// TrashView.qml's centred line while empty, reading, or showing an error.
    pub fn empty_line(&self) -> Option<(String, bool)> {
        let view = &self.host.view;
        let paint = self.paint.borrow();
        if paint.total > 0 || !view.opened {
            return None;
        }
        Some(match &paint.error_text {
            Some(text) => (text.clone(), true),
            None if view.busy() => (self.catalog.tr("trash.reading"), false),
            None => (self.catalog.tr("trash.is_empty"), false),
        })
    }

    /// A pointer move over the rows; a move to the point the keyboard quieted is not a move, so the wash stays off.
    pub fn pointer_moved(
        &mut self,
        at: gpui::Point<Pixels>,
        index: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if !self.pointer.moved(at) {
            return;
        }
        self.hover(index, cx);
    }

    fn row_at(&self, y: Pixels) -> Option<usize> {
        let bounds = self.paint.borrow().bounds?;
        let y = y - bounds.origin.y;
        if y < px(0.) || y >= bounds.size.height {
            return None;
        }
        let at = ((f32::from(y) + self.host.view.scroll_y) / self.board().row_h).floor();
        (at >= 0. && (at as usize) < self.host.view.total).then_some(at as usize)
    }
}

impl Render for TrashPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.evict(window, cx);
        // Every Trash label draws in the system font the list follows, never a family fixed at mount.
        let face = crate::list::Typeface::for_window(window, cx);
        self.set_face(&face, cx);
        self.fit_restore(window);
        self.sync_keys_away(window, cx);
        let ink = self.paint.borrow().ink;
        let now = cx.background_executor().now();
        let reading = self.presentation_loading && self.reading_from.is_some_and(|at| now >= at);
        if reading {
            self.loading_at.get_or_insert(now);
        }
        let empty = if self.presentation_loading {
            reading.then(|| (self.catalog.tr("trash.reading"), false))
        } else {
            self.empty_line()
        }
        .map(|(text, error)| {
            div()
                .debug_selector(|| "trash-empty-line".into())
                .absolute()
                .inset_0()
                // Centred beside the places a window-wide strip runs over.
                .left(px(self.inset))
                .flex()
                .items_center()
                .justify_center()
                .text_size(self.board().body)
                .text_color(if error { ink.error } else { ink.muted })
                .child(SharedString::from(text))
        });
        let list = div()
            .debug_selector(|| "trash-list-area".into())
            .relative()
            .flex_1()
            .min_h(px(0.))
            .when(!self.presentation_loading, |list| {
                list.child(super::list_accessibility::AccessibleList::new(
                    self.paint.clone(),
                    cx.entity().downgrade(),
                    self.catalog.tr("trash.title"),
                ))
            })
            .when(self.presentation_loading, |list| {
                list.child(backdrop(Producer::Listing, ink.background))
            })
            .on_mouse_move(cx.listener(move |pane, event: &MouseMoveEvent, _, cx| {
                if pane.bar_move(
                    event.position,
                    event.pressed_button == Some(MouseButton::Left),
                    cx,
                ) {
                    return;
                }
                let index = pane.row_at(event.position.y);
                pane.pointer_moved(event.position, index, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |pane, event: &MouseDownEvent, window, cx| {
                    window.focus(&pane.focus, cx);
                    if pane.bar_press(event.position, cx) {
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(index) = pane.row_at(event.position.y) {
                        pane.click_row(index, event.modifiers.control, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|pane, _: &MouseUpEvent, _, cx| pane.bar_release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|pane, _: &MouseUpEvent, _, cx| pane.bar_release(cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |pane, event: &MouseDownEvent, _, cx| {
                    let index = pane.row_at(event.position.y);
                    let bounds = pane.paint.borrow().bounds;
                    let (x, y) = bounds.map_or((0., 0.), |bounds| {
                        (
                            f32::from(bounds.origin.x),
                            f32::from(bounds.origin.y) - pane.board().top(),
                        )
                    });
                    pane.right_click(
                        index,
                        f32::from(event.position.x) - x,
                        f32::from(event.position.y) - y,
                        cx,
                    );
                }),
            )
            .on_scroll(cx.listener(|pane, event: &ScrollEvent, _, cx| {
                let row = px(pane.board().row_h);
                pane.wheel(-f32::from(event.delta.pixel_delta(row).y), cx);
                cx.stop_propagation();
            }))
            .when(!self.presentation_loading, |list| {
                list.child(self.scrollbar(window, cx))
            });
        div()
            .debug_selector(|| "trash-view".into())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(self.paint.borrow().font.family.clone())
            .track_focus(&self.focus)
            .child(self.strip(window, cx))
            .child(self.body(self.header(window, cx), list))
            .children(empty)
            .into_any_element()
    }
}
