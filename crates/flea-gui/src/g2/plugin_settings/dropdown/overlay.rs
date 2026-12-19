//! The choice menu's window overlay and its pointer and accessibility targets.
use super::{env, Outcome, PluginsPane};
use crate::g2::context_menus::element::MenuElement;
use gpui::{
    anchored, deferred, div, point, prelude::*, px, AnyElement, Context, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, Window,
};

impl PluginsPane {
    pub(crate) fn menu_row_at(&self, position: Point<Pixels>) -> bool {
        self.page.rows().iter().enumerate().any(|(index, row)| {
            self.opens_menu(index)
                && self
                    .probe
                    .bounds(&format!("row:{}", row.id()))
                    .is_some_and(|bounds| bounds.contains(&position))
        })
    }

    fn click_menu_at(&mut self, x: f32, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_menu(window);
        let Some(open) = &self.menu.open else {
            return;
        };
        let outcome = self
            .menu
            .menu
            .borrow_mut()
            .click(x, y, None, "", &env(&open.face), window);
        self.answer_menu(outcome, cx);
    }

    pub(in crate::g2::plugin_settings) fn accessible_menu(
        &self,
        cx: &Context<Self>,
    ) -> MenuElement {
        let owner = cx.entity().downgrade();
        MenuElement::new(self.menu.menu.clone(), px(self.radius)).with_accessible_click(
            move |x, y, window, cx| {
                let _ = owner.update(cx, |pane, cx| pane.click_menu_at(x, y, window, cx));
            },
        )
    }

    /// The card over the whole window while it shows; a press picks an option or closes it.
    pub(in crate::g2::plugin_settings) fn menu_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = &self.menu.menu;
        if !menu.borrow().visible() {
            return None;
        }
        let work = menu.borrow().work;
        let ground = div().w(px(work.w)).h(px(work.h));
        // A closing card fades out without taking the pointer.
        let ground = if let Some(open) = &self.menu.open {
            let (hover, wheel) = (menu.clone(), menu.clone());
            let hover_face = open.face.clone();
            let (hover_view, wheel_view) = (cx.entity(), cx.entity());
            ground
                .occlude()
                .debug_selector(|| "plugins-choice-menu".into())
                .on_any_mouse_down(cx.listener(|pane, event: &MouseDownEvent, window, cx| {
                    if event.button == MouseButton::Left {
                        pane.click_menu_at(
                            event.position.x.into(),
                            event.position.y.into(),
                            window,
                            cx,
                        );
                    } else {
                        pane.answer_menu(Outcome::Closed, cx);
                    }
                    cx.stop_propagation();
                }))
                .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                    let (x, y) = (event.position.x.into(), event.position.y.into());
                    let outcome = hover
                        .borrow_mut()
                        .pointer_moved(x, y, &env(&hover_face), window);
                    if outcome == Outcome::Redraw {
                        hover_view.update(cx, |_, cx| cx.notify());
                    }
                    cx.stop_propagation();
                })
                .on_scroll(move |event: &ScrollEvent, _, cx| {
                    if wheel.borrow_mut().scroll(event) != Outcome::Nothing {
                        wheel_view.update(cx, |_, cx| cx.notify());
                    }
                    cx.stop_propagation();
                })
                .child(self.accessible_menu(cx))
        } else {
            ground.child(MenuElement::new(menu.clone(), px(self.radius)))
        };
        Some(
            deferred(anchored().position(point(px(0.), px(0.))).child(ground))
                .with_priority(2)
                .into_any_element(),
        )
    }
}
