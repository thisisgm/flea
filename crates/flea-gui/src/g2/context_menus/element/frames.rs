//! A menu draws one frame per card, each under its own Reveal.qml opacity; a frame at opacity 0 draws nothing.
use super::{paint_card, MenuElement, MenuInk};
use crate::{g2::context_menus::menu::Menu, list::Palette, palette::Theme};
use gpui::{div, prelude::*, App, Window};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Card,
    Flyout,
    Retired,
}

mod accessibility;
pub(super) use accessibility::ClickOwner;

impl MenuElement {
    pub(in crate::g2::context_menus) fn with_accessibility(
        mut self,
        owner: gpui::WeakEntity<crate::state::Shell>,
    ) -> Self {
        self.owner = Some(Rc::new(move |choice, window, cx| {
            let _ = owner.update(cx, |shell, cx| shell.menu_a11y_click(choice, window, cx));
        }));
        self
    }
    pub(crate) fn with_accessible_click(
        mut self,
        click: impl Fn(f32, f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        let menu = self.menu.clone();
        self.owner = Some(Rc::new(move |choice, window, cx| {
            let point = choice.point(&menu.borrow());
            if let Some((x, y)) = point {
                click(x, y, window, cx);
            }
        }));
        self
    }

    // The test platform can activate its accessibility tree but cannot send an ActionRequest.
    #[cfg(test)]
    pub(crate) fn test_accessible_click(
        &self,
        index: usize,
    ) -> impl Fn(&mut Window, &mut App) + use<> {
        let owner = self.owner.clone().expect("menu has an accessibility owner");
        let menu = self.menu.borrow();
        let card = menu.card.as_ref().expect("menu is open");
        let label = &card.built.lines[index].label.as_ref().unwrap().text;
        let choice = accessibility::Choice::new(Part::Card, card, index, label);
        move |window, cx| owner(&choice, window, cx)
    }
}

impl RenderOnce for MenuElement {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let parts = if self.faded {
            vec![(Part::Retired, 1.)]
        } else {
            let now = cx.background_executor().now();
            let mut menu = self.menu.borrow_mut();
            let moving = menu.sample_fades(now, cx.reduce_motion());
            let mut parts = Vec::new();
            if let Some((_, alpha)) = menu.revealed_card() {
                parts.push((Part::Card, alpha));
            }
            if menu.flyout.is_some() {
                parts.push((Part::Flyout, menu.fades.flyout_frame.opacity));
            }
            drop(menu);
            if moving {
                crate::feedback::spinner::request_frame(window, cx);
            }
            parts
        };
        let radius = self.radius;
        // GPUI splits a quad with no visible ink into four strips, so a frame nobody can see paints nothing at all.
        div().absolute().size_full().children(
            parts
                .into_iter()
                .filter(|(_, alpha)| *alpha > 0.)
                .map(|(part, alpha)| {
                    div()
                        .absolute()
                        .size_full()
                        .opacity(alpha)
                        .child(accessibility::Surface {
                            menu: Rc::clone(&self.menu),
                            owner: self.owner.clone(),
                            radius,
                            part,
                        })
                }),
        )
    }
}

pub(in crate::g2::context_menus) fn ink(window: &Window, cx: &App) -> MenuInk {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    // A failed provider and a destructive row read in the theme's error role.
    MenuInk {
        error: theme.error,
        tags: theme.tag_menu_inks,
        ..MenuInk::on_surface(
            &Palette::inherited(&window.text_style(), theme),
            theme.surface,
        )
    }
}

fn paint(
    menu: &Rc<RefCell<Menu>>,
    part: Part,
    radius: gpui::Pixels,
    ink: &MenuInk,
    origin: gpui::Point<gpui::Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let menu = menu.borrow();
    let (card, lit) = match part {
        Part::Card => (
            menu.revealed_card().map(|(card, _)| card),
            menu.keyboard_flyout().and_then(|flyout| flyout.parent),
        ),
        Part::Flyout => (menu.flyout.as_ref().map(|flyout| &flyout.card), None),
        Part::Retired => (menu.faded.as_ref().map(|faded| &faded.flyout.card), None),
    };
    if let Some(card) = card {
        paint_card(card, lit, radius, ink, origin, window, cx);
    }
}
