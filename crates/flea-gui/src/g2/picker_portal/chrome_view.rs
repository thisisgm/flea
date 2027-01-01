//! The picker's bare chrome marks surround its shared path strip.
use super::view::{GAP, SIDE};
use super::Picker;
use crate::{g2::picker_listing::chrome::PathBar, list::Palette};
use gpui::{accesskit::Action, div, prelude::*, px, Context, Entity, Render, WeakEntity, Window};
use std::{cell::RefCell, rc::Rc};

// picker-path: each bare chrome mark takes a 24 px slot the strip's height.
const MARK_WIDTH: f32 = 24.;

#[cfg(test)]
thread_local! {
    /// The marks the last render drew, for a test that reads each mark's painted ink.
    pub(crate) static DRAWN: std::cell::Cell<Option<Rc<RefCell<crate::path::chrome::Frame>>>> = const { std::cell::Cell::new(None) };
}

pub struct ChromeView {
    pub picker: WeakEntity<Picker>,
    pub path: Entity<PathBar>,
}

impl Render for ChromeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let Some(picker) = self.picker.upgrade() else {
            return div();
        };
        let owner = picker.read(cx);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let mut palette = Palette::inherited(&window.text_style(), theme);
        palette.muted_frame = crate::palette::control_ink(palette.background, palette.muted_frame);
        let size = super::size::Size::of(window, cx);
        let frame = Rc::new(RefCell::new(crate::path::chrome::Frame::default()));
        #[cfg(test)]
        DRAWN.set(Some(frame.clone()));
        let mode = owner.browse.listing.read(cx).view_mode();
        let buttons = [
            (
                "picker-back",
                "arrow-left",
                "back",
                Some(&owner.chrome.back),
            ),
            ("picker-up", "arrow-up", "up", Some(&owner.chrome.up)),
            ("picker-search", "search", "search", None),
            ("picker-filter", "filter", "filter", None),
            ("picker-list", "list", "viewList", None),
            ("picker-grid-view", "grid", "viewGrid", None),
        ];
        let mut controls = Vec::new();
        for (index, (id, glyph, action, focus)) in buttons.into_iter().enumerate() {
            let selected = match index {
                TOOLBAR_SEARCH => Some(owner.search.owner.active()),
                TOOLBAR_FILTER => Some(owner.find.owner.up()),
                TOOLBAR_LIST | TOOLBAR_GRID => Some(mode == glyph),
                _ => None,
            };
            let enabled = owner.toolbar_enabled(index);
            let ink = if enabled {
                palette.mark(selected.unwrap_or(true))
            } else {
                palette.controls.disabled_ink
            };
            let label = crate::path::chrome::action_label(&owner.locale.catalog, action);
            let slot = owner
                .chrome
                .probe
                .attach(div().relative(), id)
                .id(id)
                .debug_selector(move || id.into())
                .w(px(size.len(MARK_WIDTH).max(crate::controls::HIT_MIN)))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center();
            let mut control = crate::controls::tooltip(
                crate::accessibility::button(slot, label.clone(), selected, enabled),
                format!("picker:{id}"),
                label,
            );
            let mark = crate::path::mark::mark(glyph, ink, frame.clone(), index);
            if !enabled {
                controls.push(control.child(mark));
                continue;
            }
            let focused =
                window.is_window_active() && focus.is_some_and(|focus| focus.is_focused(window));
            if let Some(focus) = focus {
                control = control.track_focus(focus);
            }
            if focused {
                control = crate::controls::dialog_button(
                    control,
                    palette.controls,
                    crate::compositor::corner(cx),
                    flea::ui_logic_file_ops::card::ButtonState {
                        focused,
                        ..Default::default()
                    },
                );
            }
            let weak = self.picker.clone();
            control = control.on_a11y_action(Action::Click, move |_, window, cx| {
                let _ = weak.update(cx, |picker, cx| picker.toolbar_press(index, window, cx));
            });
            // Separate pointer timing from keyboard activation and accessible Click.
            let pressed = picker.clone();
            let handle = picker.clone();
            let pointer = div()
                .id("picker-button-pointer")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .when(!focused, |pointer| {
                    crate::controls::toolbar(pointer, palette.controls)
                })
                .child(mark)
                .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                    let now = cx.background_executor().now();
                    pressed.update(cx, |picker, _| picker.chrome.pressed_at = Some(now));
                })
                .on_click(move |event, window, cx| {
                    if matches!(event, gpui::ClickEvent::Mouse(_))
                        && crate::path::tap::short_press(
                            handle.read(cx).chrome.pressed_at,
                            cx.background_executor().now(),
                        )
                    {
                        handle.update(cx, |picker, cx| picker.toolbar_press(index, window, cx));
                    }
                });
            controls.push(control.child(pointer));
        }
        let mut controls = controls.into_iter();
        div()
            .size_full()
            .relative()
            .flex()
            .items_center()
            .gap(size.px(GAP))
            .px(size.px(SIDE))
            .children(controls.next())
            .children(controls.next())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .debug_selector(|| "picker-path-slot".into())
                    // Capture runs before the strip's own press, so the picker decides: a parent crumb navigates, any other click opens the entry.
                    .capture_any_mouse_down(move |event, window, cx| {
                        picker.update(cx, |picker, cx| picker.path_press(event, window, cx));
                    })
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.path.clone()),
            )
            .children(controls)
            // As in the main toolbar, the rule sits inside the full-height path slot.
            .child(
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .w_full()
                    .h(px(1.))
                    .bg(palette.foreground.opacity(0.12)),
            )
    }
}

pub(super) const TOOLBAR_BACK: usize = 0;
pub(super) const TOOLBAR_UP: usize = 1;
pub(super) const TOOLBAR_SEARCH: usize = 2;
pub(super) const TOOLBAR_FILTER: usize = 3;
pub(super) const TOOLBAR_LIST: usize = 4;
pub(super) const TOOLBAR_GRID: usize = 5;

impl Picker {
    pub(super) fn toolbar_enabled(&self, index: usize) -> bool {
        !self.answered()
            && !self.accept_state().submitting()
            && !self.folder_busy()
            && self.chrome.menu.is_none()
            && self.chrome.menu_view.is_none()
            && match index {
                TOOLBAR_BACK => !self.backend_unavailable() && self.can_go_back(),
                TOOLBAR_UP => self.can_go_up(),
                TOOLBAR_SEARCH => !self.backend_unavailable(),
                TOOLBAR_FILTER => {
                    !self.backend_unavailable()
                        && (self.search.owner.active() || self.find.stamp.is_some())
                }
                TOOLBAR_LIST => true,
                TOOLBAR_GRID => {
                    !self.search.owner.active()
                        || self.search.owner.session.kind
                            != flea::ui_logic_file_search::Kind::Contents
                }
                _ => false,
            }
    }

    fn toolbar_press(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.toolbar_enabled(index) {
            return;
        }
        window.focus(&self.focus, cx);
        match index {
            TOOLBAR_BACK => self.go_back(cx),
            TOOLBAR_UP => self.go_up(cx),
            TOOLBAR_SEARCH => {
                if !self.search_exit(cx) {
                    self.search_action("search", window, cx);
                }
            }
            TOOLBAR_FILTER => {
                if !self.find_escape(cx) {
                    self.find_start(window, cx);
                }
            }
            TOOLBAR_LIST => self.user_set_view("list", cx),
            TOOLBAR_GRID => self.user_set_view("grid", cx),
            _ => {}
        }
    }
}

#[cfg(test)]
#[gpui::test]
fn picker_toolbar_accepts_direct_activation_and_rechecks_modal_state(
    cx: &mut gpui::TestAppContext,
) {
    let mut fixture = super::tests::fixture::fixture(cx, "{}", None);
    let picker = fixture.picker.clone();
    fixture.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            assert!(!picker.toolbar_enabled(0));
            picker.set_view("list", cx);
            picker.toolbar_press(TOOLBAR_GRID, window, cx);
            assert_eq!(picker.browse.listing.read(cx).view_mode(), "grid");
            picker.chrome.menu = Some(0);
            assert!(!picker.toolbar_enabled(TOOLBAR_LIST));
            picker.toolbar_press(TOOLBAR_LIST, window, cx);
            assert_eq!(picker.browse.listing.read(cx).view_mode(), "grid");
            picker.chrome.menu = None;
            picker.toolbar_press(TOOLBAR_LIST, window, cx);
            assert_eq!(picker.browse.listing.read(cx).view_mode(), "list");
        });
    });
}
