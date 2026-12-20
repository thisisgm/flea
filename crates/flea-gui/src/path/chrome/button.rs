//! The toolbar button owns pointer capture, its sized mark and its focus frame.
use super::{action_label, ChromeView, Sizes, ACTIONS, GLYPHS, MODES, PREVIEW, SIDEBAR};
use crate::path::mark::{mark_ink, mark_sized};
use gpui::{
    accesskit::Action, canvas, div, prelude::*, px, AppContext, Context, MouseButton, Render,
    SharedString, Window,
};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Labels {
    catalog: Weak<flea::i18n::I18n>,
    words: [SharedString; ACTIONS.len()],
}

impl Labels {
    pub(super) fn update(&mut self, catalog: &Arc<flea::i18n::I18n>) {
        let identity = Arc::downgrade(catalog);
        if !self.catalog.ptr_eq(&identity) {
            self.catalog = identity;
            self.words = ACTIONS.map(|action| action_label(catalog, action).into());
        }
    }
}

/// The mark a button draws: the preview toggle shows its state, every other button its control glyph.
pub(super) fn drawn_glyph(index: usize, preview: Option<bool>) -> &'static str {
    match (index, preview) {
        (PREVIEW, Some(true)) => "preview-on",
        (PREVIEW, _) => "preview-off",
        _ => GLYPHS[index],
    }
}

impl ChromeView {
    pub(super) fn button(
        &self,
        sizes: Sizes,
        index: usize,
        enabled: bool,
        resting: gpui::Hsla,
        foreground: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let frame = self.frame.clone();
        {
            let mut frame = frame.borrow_mut();
            frame.controls[index].visible = true;
            frame.controls[index].reachable = true;
            frame.controls[index].enabled = enabled;
        }
        let live = enabled && self.inputs.live;
        let control = frame.borrow().controls[index];
        let focused = control.focused && live;
        let ink = mark_ink(enabled, focused, resting, foreground);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
        let fill = (live && (control.pointer_over || control.pressed))
            .then_some(colors.secondary[if control.pressed { 2 } else { 1 }]);
        let plate = || {
            div()
                .absolute()
                .left(px(((sizes.slot - sizes.ring) / 2.).round()))
                .top(px(((sizes.inner() - sizes.ring) / 2.).round()))
                .size(px(sizes.ring))
                .rounded(px(self.inputs.corner / 2.))
        };
        let selected = MODES
            .iter()
            .find(|(slot, _)| *slot == index)
            .map(|(_, mode)| self.inputs.view == *mode)
            .or_else(|| (index == PREVIEW).then_some(self.inputs.preview).flatten())
            .or_else(|| (index == SIDEBAR).then_some(self.inputs.sidebar).flatten());
        let label = self.labels.words[index].clone();
        let tip = (index == PREVIEW && live).then(|| label.clone());
        crate::accessibility::button(
            div()
                .id(("chrome-button", index))
                .when_some(tip, |button, tip| {
                    button.tooltip(move |_, cx| cx.new(|_| PreviewTip(tip.clone())).into())
                }),
            label,
            selected,
            live,
        )
        .w(px(sizes.slot))
        .h(px(sizes.band))
        .flex_none()
        .relative()
        .flex()
        .justify_center()
        // Keep a disabled former focus owner mounted until key navigation rehomes it.
        .when(live || control.focused, |button| {
            button.track_focus(&self.focus[index])
        })
        .when(live, |button| {
            let owner = cx.entity().downgrade();
            button.on_a11y_action(Action::Click, move |_, _, cx| {
                let _ = owner.update(cx, |view, cx| view.activate_button(index, cx));
            })
        })
        .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
        .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
            let mut frame = view.frame.borrow_mut();
            let control = &mut frame.controls[index];
            let was_hovered = control.hovered;
            control.pointer_over = *hovered;
            control.hovered = control.pointer_over && control.enabled && view.inputs.live;
            let down = control.pointer_down && control.hovered && control.enabled;
            if control.pressed != down || control.hovered != was_hovered {
                control.set_pressed(down, cx.background_executor().now(), cx.reduce_motion());
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                if live && view.inputs.live {
                    let mut frame = view.frame.borrow_mut();
                    let control = &mut frame.controls[index];
                    control.pointer_down = true;
                    control.press_origin = Some(event.position);
                    control.press_at = Some(cx.background_executor().now());
                    control.set_pressed(true, cx.background_executor().now(), cx.reduce_motion());
                    drop(frame);
                    cx.notify();
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |view, event: &gpui::MouseUpEvent, _, cx| {
                let mut frame = view.frame.borrow_mut();
                let control = &mut frame.controls[index];
                let activate = live
                    && view.inputs.live
                    && control.pointer_down
                    && super::super::tap::within_threshold(control.press_origin, event.position)
                    && super::super::tap::short_press(
                        control.press_at,
                        cx.background_executor().now(),
                    )
                    && control.pressed
                    && control
                        .bounds
                        .is_some_and(|bounds| bounds.contains(&event.position));
                control.pointer_down = false;
                control.set_pressed(false, cx.background_executor().now(), cx.reduce_motion());
                drop(frame);
                cx.notify();
                if activate {
                    view.activate_button(index, cx);
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |view, _, _, cx| {
                let mut frame = view.frame.borrow_mut();
                let control = &mut frame.controls[index];
                if control.pointer_down {
                    control.pointer_down = false;
                    control.set_pressed(false, cx.background_executor().now(), cx.reduce_motion());
                    cx.notify();
                }
            }),
        )
        .when(focused, |button| {
            button.child(
                plate()
                    .rounded_l(px(0.))
                    .bg(fill.unwrap_or(colors.secondary[3]))
                    .child(crate::controls::edge(colors.focus)),
            )
        })
        .when_some(fill.filter(|_| !focused), |button, fill| {
            button.child(plate().bg(fill))
        })
        .child(
            div()
                .h(px(sizes.inner()))
                .flex()
                .items_center()
                .child(mark_sized(
                    drawn_glyph(index, self.inputs.preview),
                    sizes.mark,
                    ink,
                    self.frame.clone(),
                    index,
                )),
        )
        .child(
            canvas(
                move |bounds, _, _| frame.borrow_mut().controls[index].bounds = Some(bounds),
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
    }

    fn activate_button(&self, index: usize, cx: &mut Context<Self>) {
        let control = self.frame.borrow().controls[index];
        if !self.inputs.live || !control.enabled || !control.reachable {
            return;
        }
        // A saved accessibility action can arrive between an input change and layout.
        let allowed = match index {
            0 => self.inputs.back,
            1 => self.inputs.up,
            2 => self.inputs.view != super::View::Grid,
            3 => self.inputs.view == super::View::Grid && self.inputs.filter,
            4 => self.inputs.view == super::View::Grid && self.inputs.sort,
            PREVIEW => self.inputs.preview.is_some(),
            SIDEBAR => self.inputs.sidebar.is_some(),
            super::COPY => self.inputs.view != super::View::Dual && !self.path.read(cx).editing(),
            _ => true,
        };
        if allowed {
            cx.emit(ACTIONS[index]);
        }
    }
}

struct PreviewTip(SharedString);

impl Render for PreviewTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let face = crate::list::Typeface::for_window(window, cx);
        let metrics = crate::list::Metrics::for_typeface(&face);
        div()
            .px(px(metrics.gap))
            .py(px(metrics.edge))
            .bg(theme.surface)
            .text_color(theme.foreground)
            .text_size(face.caption)
            .font_family(face.font.family)
            .child(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::{suggestions::Unranked, view::PathView};
    use crate::window::startup::View;
    use gpui::{accesskit::Node, Element, TestAppContext};
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    #[test]
    fn the_preview_button_draws_its_state_and_keeps_its_control_name() {
        assert_eq!(GLYPHS[PREVIEW], "eye");
        assert_eq!(drawn_glyph(PREVIEW, None), "preview-off");
        assert_eq!(drawn_glyph(PREVIEW, Some(false)), "preview-off");
        assert_eq!(drawn_glyph(PREVIEW, Some(true)), "preview-on");
        for index in (0..GLYPHS.len()).filter(|&index| index != PREVIEW) {
            assert_eq!(drawn_glyph(index, Some(true)), GLYPHS[index]);
        }
    }

    #[gpui::test]
    fn toolbar_accessibility_uses_the_visible_mode_and_rechecks_saved_actions(
        cx: &mut TestAppContext,
    ) {
        let catalog = Arc::new(crate::test_catalogs::english());
        let path = cx.new(|cx| PathView::new(catalog, Box::new(Unranked), cx));
        let chrome = cx.new(|cx| {
            ChromeView::new(
                path,
                super::super::Inputs {
                    view: View::Grid,
                    preview: None,
                    sidebar: None,
                    live: true,
                    back: false,
                    up: true,
                    filter: true,
                    sort: true,
                    corner: 0.,
                },
                cx,
            )
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        let _subscription = chrome.update(cx, |_, cx| {
            cx.subscribe_self(move |_, action: &&'static str, _| seen.borrow_mut().push(*action))
        });
        chrome.update(cx, |view, cx| {
            let sizes = Sizes::at(&crate::list::Typeface::omarchy_default());
            for (index, label, selected) in [
                (1, "Parent folder", None),
                (3, "Filter", None),
                (5, "List view", Some(false)),
                (7, "Grid view", Some(true)),
                (10, "Copy folder path", None),
            ] {
                let control = view.button(
                    sizes,
                    index,
                    true,
                    gpui::Hsla::default(),
                    gpui::Hsla::default(),
                    cx,
                );
                let mut node = Node::new(control.a11y_role().unwrap());
                control.write_a11y_info(&mut node);
                assert_eq!(node.role(), gpui::Role::Button);
                assert_eq!(node.label(), Some(label));
                assert_eq!(node.is_selected(), selected);
                assert!(node.supports_action(Action::Click));
            }
            view.activate_button(5, cx);
            view.inputs.up = false;
            view.activate_button(1, cx);
            view.inputs.view = View::Dual;
            view.activate_button(3, cx);
            view.activate_button(10, cx);
            view.inputs.live = false;
            view.activate_button(7, cx);
        });
        cx.run_until_parked();
        assert_eq!(*events.borrow(), ["viewList"]);
    }

    #[gpui::test]
    fn sidebar_toggle_announces_the_hidden_rail_and_refuses_stale_activation(
        cx: &mut TestAppContext,
    ) {
        let catalog = Arc::new(crate::test_catalogs::english());
        let path = cx.new(|cx| PathView::new(catalog, Box::new(Unranked), cx));
        let chrome = cx.new(|cx| {
            let inputs = super::super::Inputs {
                view: View::List,
                preview: None,
                sidebar: Some(false),
                live: true,
                back: false,
                up: true,
                filter: true,
                sort: true,
                corner: 0.,
            };
            ChromeView::new(path, inputs, cx)
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = events.clone();
        let _subscription = chrome.update(cx, |_, cx| {
            cx.subscribe_self(move |_, action: &&'static str, _| seen.borrow_mut().push(*action))
        });
        chrome.update(cx, |view, cx| {
            let sizes = Sizes::at(&crate::list::Typeface::omarchy_default());
            let control = view.button(
                sizes,
                SIDEBAR,
                true,
                gpui::Hsla::default(),
                gpui::Hsla::default(),
                cx,
            );
            let mut node = Node::new(control.a11y_role().unwrap());
            control.write_a11y_info(&mut node);
            assert_eq!(node.role(), gpui::Role::Button);
            assert_eq!(node.label(), Some("Sidebar"));
            assert_eq!(node.is_selected(), Some(false));
            assert!(node.supports_action(Action::Click));
            view.activate_button(SIDEBAR, cx);
            view.inputs.sidebar = None;
            view.activate_button(SIDEBAR, cx);
        });
        cx.run_until_parked();
        assert_eq!(*events.borrow(), ["sidebar"]);
    }

    #[test]
    fn sidebar_toggle_keeps_the_address_reserve_in_a_narrow_toolbar() {
        let face = crate::list::Typeface::omarchy_default();
        // At 440 px the Grid toolbar can reserve the full address even with the extra slot.
        let width = gpui::px(440.);
        let reserve = super::super::MIN_ADDRESS_CAPTIONS * f32::from(face.caption);
        for (sidebar, buttons, dividers, gaps) in [(false, 11., 3., 14.), (true, 12., 4., 16.)] {
            let sizes = Sizes::toolbar(&face, width, sidebar);
            let used = buttons * sizes.slot + dividers + gaps * sizes.gap + 2. * sizes.pad;
            assert!(
                f32::from(width) - used >= reserve,
                "sidebar {sidebar}: {used} px of controls leave less than {reserve} px"
            );
        }
    }
}
