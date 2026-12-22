//! A menu draws one frame per card, each under its own Reveal.qml opacity; a frame at opacity 0 draws nothing.
use super::{paint_card, MenuElement, MenuInk};
use crate::{g2::context_menus::menu::Menu, list::Palette, palette::Theme};
use gpui::{div, prelude::*, App, Window};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Card,
    Flyout,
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let menu = self.menu.borrow();
        let parts = [
            menu.card.is_some().then_some(Part::Card),
            menu.flyout.is_some().then_some(Part::Flyout),
        ];
        div()
            .absolute()
            .size_full()
            .children(parts.into_iter().flatten().map(|part| {
                div().absolute().size_full().child(accessibility::Surface {
                    menu: Rc::clone(&self.menu),
                    owner: self.owner.clone(),
                    radius: self.radius,
                    part,
                })
            }))
    }
}

pub(in crate::g2::context_menus) fn ink(window: &Window, cx: &App) -> MenuInk {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    // A failed provider and a destructive row read in the theme's error role.
    MenuInk {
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
            menu.card.as_ref(),
            menu.keyboard_flyout().and_then(|flyout| flyout.parent),
        ),
        Part::Flyout => (menu.flyout.as_ref().map(|flyout| &flyout.card), None),
    };
    if let Some(card) = card {
        paint_card(card, lit, radius, ink, origin, window, cx);
    }
}
