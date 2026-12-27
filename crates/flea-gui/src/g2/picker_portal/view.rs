//! The chooser's own bands, title, answers and status, drawn to the picker boards; the body belongs to the listing owner.
use super::answers::answer;
use super::drawn::{Painted, Slot};
use super::picker::Picker;
use super::size::Size;
use crate::g2::context_menus::menu::Face;
use crate::list::Palette;
use flea::ui_logic_picker_portal as logic;
use gpui::{
    div, prelude::*, px, ClickEvent, Context, KeyDownEvent, MouseButton, SharedString, Window,
};

// The padded dialog action row and its controls scale with the chooser's spacing.
const ANSWERS_HEIGHT: f32 = 59.;
pub(super) const SIDE: f32 = 14.;
pub(super) const GAP: f32 = 9.;
// The bands' rules use foreground at 24%.
const RULE: f32 = 0.24;

impl Picker {
    // The labels the answer row draws now: Replace stands in for the answer while the asked review stands.
    pub fn answer_label(&self) -> SharedString {
        if self.accept_state().collision_review() {
            self.labels.replace.clone()
        } else {
            self.labels
                .accept(&self.locale.catalog, &self.req, self.marks.len())
        }
    }

    // Only a plain answer carries the default's accent frame and wash.
    pub fn answer_is_default(&self) -> bool {
        !self.accept_state().collision_review()
    }

    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.answered() {
            return;
        }
        self.browse.window = Some(window.window_handle());
        if self.paste_key_waits(event, cx) {
            return cx.stop_propagation();
        }
        // New Folder's card holds the keyboard while it is open (0401-picker-new-folder).
        if self.chrome.folder.is_some() {
            self.folder_key(event, window, cx);
            return;
        }
        // The shared path entry answers its own keys; what it lets through is typed into it, never into the chooser.
        let path = self.browse.path_view(cx);
        if path.read(cx).holds_keyboard(window) {
            return;
        }
        if self.popup_menu_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key == "enter" {
            self.record_submission_focus(window, cx);
        }
        if self.network_key(event, cx)
            || self.search_key(event, window, cx)
            || self.confirm_key(event, window, cx)
            || self.rail_key(event, window, cx)
            || self.paste_path_key(event, window, cx)
            || self.parity_key(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        let location_shortcut = key == "l" && held.control && !held.alt && !held.shift;
        if self.save_name_key(event, location_shortcut, window, cx) {
            return;
        }
        if self.find.owner.typing() {
            if location_shortcut && self.find.entry.marked.is_none() {
                self.find_update(
                    |filter, pane| {
                        filter.commit(pane);
                        None
                    },
                    cx,
                );
                path.update(cx, |view, cx| view.open(window, cx));
                cx.stop_propagation();
                return;
            }
            if self.find_key(event, window, cx) {
                cx.stop_propagation();
                return;
            }
            if self.find.owner.typing() {
                return;
            }
        }
        if key == "escape" {
            cx.stop_propagation();
            if self.search_exit(cx) {
                window.focus(&self.focus, cx);
                return;
            }
            if self.find_escape(cx) {
                return;
            }
            if self.escape_listing(cx) == crate::g2::picker_listing::Escape::Cancel {
                self.cancel(cx);
            }
            return;
        }
        if self.find_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        let cursor = self.listing.cursor;
        match key {
            "up" => self.move_cursor(cursor.saturating_sub(1), cx),
            "down" => self.move_cursor(cursor + 1, cx),
            "home" => self.move_cursor(0, cx),
            "end" => self.move_cursor(self.listing.total.saturating_sub(1), cx),
            "enter" if self.search.owner.active() && self.search.owner.session.live() => {
                self.search_enter(cx)
            }
            "enter" => self.activate_cursor(cx),
            "tab" if self.browse.filename.is_some() => {
                self.browse.focus_filename = true;
                cx.notify();
            }
            // keys.toml's pathBar rows, ":" and Ctrl+L, open the shared entry on the drawn folder.
            "l" if location_shortcut => path.update(cx, |view, cx| view.open(window, cx)),
            _ if event.keystroke.key_char.as_deref() == Some(":") => {
                path.update(cx, |view, cx| view.open(window, cx))
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.popup_menu.close_if_resized(Face::Header, window);
        // The picker window's root, so the whole frame paints in the locale's direction.
        let direction =
            crate::locale_geometry::Direction::from_locale(self.locale.catalog.locale());
        window.set_layout_mirrored(direction.is_rtl());
        let face = crate::list::Typeface::for_window(window, cx);
        let size = Size::of(window, cx);
        self.place_focus(window, cx);
        self.submission_focus(window, cx);
        if self.chrome.folder.is_none()
            && ((!self.filter_enabled() && self.chrome.filter.is_focused(window))
                || (!self.can_new_folder() && self.chrome.new_folder.is_focused(window)))
        {
            window.focus(&self.chrome.cancel, cx);
        }
        if (!self.toolbar_enabled(super::chrome_view::TOOLBAR_BACK)
            && self.chrome.back.is_focused(window))
            || (!self.toolbar_enabled(super::chrome_view::TOOLBAR_UP)
                && self.chrome.up.is_focused(window))
        {
            let focus = if self.backend_unavailable() {
                &self.chrome.cancel
            } else {
                &self.focus
            };
            window.focus(focus, cx);
        }
        self.read_control_focus(window, cx);
        self.chrome.probe.clear();
        let query_typing = self.find.owner.typing() || self.search.owner.typing();
        let focused = !query_typing && self.focus.is_focused(window);
        if !focused || self.chrome.menu.is_some() || self.popup_menu.opened() {
            self.cancel_refresh_return();
        }
        let tips_blocked = self.popup_menu.opened()
            || self.chrome.menu_view.is_some()
            || self.browse.path_view(cx).read(cx).jump.shown();
        self.browse.listing.update(cx, |listing, _| {
            listing.set_listing_focus(focused, query_typing, tips_blocked)
        });
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let mut palette = Palette::inherited(&window.text_style(), theme);
        palette.muted_frame = crate::palette::control_ink(theme.surface, palette.muted_frame);
        self.browse
            .listing
            .update(cx, |listing, _| listing.set_selection_fill(palette.marked));
        let reviewing = self.accept_state().collision_review();
        let available = if reviewing {
            !self.folder_busy() && logic::replace_allowed(&self.accept_state())
        } else {
            self.can_accept()
        };
        self.drawn.render(Painted {
            cancel: self.labels.cancel.clone(),
            answer: self.answer_label(),
            answer_enabled: available,
            foreground: palette.foreground,
            themed: cx
                .try_global::<crate::palette::ParsedTheme>()
                .is_some_and(|loaded| loaded.0),
            sizes: (size.body, size.body_small),
        });
        let rule = palette.foreground.opacity(RULE);
        // Only a portal identity follows the title, in caption size after a muted dot, the way PickerChrome.qml draws it.
        let requester = self.labels.requester.clone().map(|requester| {
            div()
                .flex()
                .items_baseline()
                .min_w_0()
                .text_size(px(size.caption))
                .child(
                    div()
                        .flex_none()
                        .text_color(palette.metadata)
                        .child("\u{a0}\u{b7}\u{a0}"),
                )
                .child(div().min_w_0().text_ellipsis().child(requester))
        });
        // The title, answer and status bands sit on the surface, a step off the pane, as the boards and PickerChrome.qml draw them.
        let surface = theme.surface;
        let title = div()
            .debug_selector(|| "picker-title-band".into())
            .relative()
            .children(self.drawn.probe(Slot::Title, [0., 0., 1., 0.]))
            .flex_none()
            .flex()
            .items_center()
            .h(size.bar)
            .px(size.px(SIDE))
            .bg(surface)
            .border_b_1()
            .border_color(rule)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_size(px(size.body))
                    .child(
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .child(self.labels.title.clone()),
                    )
                    .children(requester),
            );
        let layout = self.answer_layout(window, &face.font, size);
        let answer_height = size.px(ANSWERS_HEIGHT).max(size.button_height() + px(1.));
        let extra_row = |id: &'static str| {
            div()
                .debug_selector(move || id.into())
                .flex_none()
                .flex()
                .items_center()
                .h(answer_height)
                .px(size.px(SIDE))
                .bg(surface)
                .border_t_1()
                .border_color(rule)
        };
        let filter_row = layout.filter_above.then(|| {
            extra_row("picker-filter-row").children(self.filter_trigger(&palette, window, cx))
        });
        let mut leading = Some(self.answer_leading(&layout, &palette, surface, size, window, cx));
        let leading_row = layout
            .leading_above
            .then(|| extra_row("picker-leading-row").children(leading.take()));
        // PickerSave.qml's status line, above Cancel and the answer, in the error ink.
        let save_line = self.save_status().map(|line| {
            div()
                .debug_selector(|| "picker-save-line".into())
                .flex_none()
                .px(size.px(SIDE))
                .pt(size.px(GAP))
                .bg(surface)
                .border_t_1()
                .border_color(rule)
                .text_size(px(size.caption))
                .text_color(palette.error_on_surface)
                .child(line)
        });
        let answers = div()
            .debug_selector(|| "picker-answers-band".into())
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(size.px(GAP))
            .h(answer_height)
            .px(size.px(SIDE))
            .bg(surface)
            .when(save_line.is_none(), |band| {
                band.border_t_1().border_color(rule)
            })
            .children(leading)
            .child(
                answer(
                    "picker-cancel",
                    self.labels.cancel.clone(),
                    flea::ui_logic_file_ops::card::ButtonState {
                        primary: false,
                        focused: window.is_window_active() && self.chrome.cancel.is_focused(window),
                        disabled: false,
                        ..Default::default()
                    },
                    (&palette, size, crate::compositor::corner(cx)),
                    &self.drawn,
                    Slot::Cancel,
                )
                .flex_none()
                .track_focus(&self.chrome.cancel)
                .on_click(cx.listener(|picker, _: &ClickEvent, _, cx| picker.cancel(cx))),
            )
            .child(
                answer(
                    "picker-answer",
                    self.answer_label(),
                    flea::ui_logic_file_ops::card::ButtonState {
                        primary: self.answer_is_default(),
                        focused: window.is_window_active() && self.chrome.answer.is_focused(window),
                        disabled: !available,
                        ..Default::default()
                    },
                    (&palette, size, crate::compositor::corner(cx)),
                    &self.drawn,
                    Slot::Answer,
                )
                .track_focus(&self.chrome.answer)
                .when(available, |button| {
                    button.on_click(cx.listener(move |picker, _: &ClickEvent, window, cx| {
                        picker.record_submission_focus(window, cx);
                        if reviewing {
                            picker.replace(cx);
                        } else {
                            picker.accept(cx);
                        }
                    }))
                }),
            );
        let footer = self.footer(&palette, theme, rule, window, &face, size);
        let folder_card = self.folder_card(window, cx);
        div()
            .relative()
            .size_full()
            .font_family(face.font.family)
            .flex()
            .flex_col()
            .bg(palette.background)
            .text_color(palette.foreground)
            .id("picker-window")
            .role(gpui::Role::Group)
            .track_focus(&self.focus)
            .key_context("Picker")
            .on_key_down(cx.listener(Self::key))
            .capture_any_mouse_down(cx.listener(Self::side_button))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::row_pointer))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::open_header_menu))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::header_release))
            .child(title)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .children(self.body.clone())
                    .children(self.drawn.probe(Slot::Body, [0.; 4])),
            )
            .children(filter_row)
            .children(leading_row)
            .children(save_line)
            .child(answers)
            .child(footer)
            .children(folder_card)
            .children(self.popup_menu_overlay(cx))
            .children(self.chrome.menu_view.clone().map(|menu| {
                div()
                    .absolute()
                    .size_full()
                    .debug_selector(|| "picker-filter-menu".into())
                    .child(menu)
            }))
            .children(self.drawn.probe(Slot::Window, [0.; 4]))
            .children(self.accessible_line(window, cx))
            .map(|root| crate::name_tip::picker_keys(root, &self.browse.listing, cx))
    }
}
