//! Overflowing Settings choices use the same checked menu as other choice controls.
use super::input::Host;
use super::{
    panel::{Press, Side},
    view::SettingsView,
};
use crate::{
    g2::context_menus::{
        element::MenuElement,
        lines::Env,
        menu::{Face, Menu, Outcome},
    },
    window::title_band,
};
use flea::{
    ui_logic_context_menus::{Entry, Text},
    ui_logic_settings_pages::rows::{focusable, Kind},
};
use gpui::{deferred, div, prelude::*, px, AnyElement, Context, MouseButton, Window};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub(super) struct ChoiceMenu {
    pub(super) menu: Rc<RefCell<Menu>>,
    origin: Option<(u64, usize, Option<usize>)>,
}

impl ChoiceMenu {
    pub(super) fn opened(&self) -> bool {
        self.origin.is_some()
    }

    fn close(&mut self) {
        self.origin = None;
        self.menu.borrow_mut().close();
    }
}

impl SettingsView {
    pub(super) fn open_choice_on_key(
        &mut self,
        stroke: &gpui::Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !(self.panel.side == Side::Pane
            && self.panel.query.is_none()
            && !stroke.modifiers.control
            && !stroke.modifiers.alt
            && !stroke.modifiers.platform
            && matches!(
                stroke.key.as_str(),
                "enter" | "return" | "kp_enter" | "space"
            ))
        {
            return false;
        }
        let overflowing_choice = self.panel.rows.get(self.panel.cursor).is_some_and(|row| {
            row.kind == Kind::Choice
                && focusable(row)
                && !row.inert
                && !row.labels.is_empty()
                && !self.fits(row, self.panel.pane.0, window)
        });
        if overflowing_choice && self.panel.section == "places" && self.panel.reveal_if_hidden() {
            cx.notify();
            return true;
        }
        self.open_choice(self.panel.generation, self.panel.cursor, None, window, cx)
    }

    pub(super) fn open_choice(
        &mut self,
        generation: u64,
        index: usize,
        hit: Option<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(row) = self.shown_row(generation, index, hit) else {
            return false;
        };
        if row.kind != Kind::Choice
            || !focusable(row)
            || row.inert
            || row.labels.is_empty()
            || self.fits(row, self.panel.pane.0, window)
        {
            return false;
        }
        let Some(bounds) = self.probe.bounds(&format!("row:{}", row.id)) else {
            return false;
        };
        let entries = row
            .labels
            .iter()
            .enumerate()
            .map(|(at, label)| {
                let action = at.to_string();
                let mut entry = Entry::leaf(
                    action.clone(),
                    Text::Data(label.resolve(&self.panel.catalog)),
                );
                entry.action = action.into();
                entry.check = Some(*label == row.value);
                entry
            })
            .collect::<Vec<_>>();
        let selected = entries.iter().position(|entry| entry.check == Some(true));
        let env = self.choice_env();
        let work = title_band::menu_work(window, cx);
        let right = f32::from(bounds.right());
        let bottom = f32::from(bounds.bottom());
        let mut menu = self.choice_menu.menu.borrow_mut();
        menu.open(
            Face::Text,
            entries.clone(),
            (right, bottom),
            work,
            "",
            &env,
            window,
        );
        let (width, height) = menu
            .card
            .as_ref()
            .map_or((0., 0.), |card| (card.frame.w, card.frame.h));
        let top = if bottom + height <= work.y + work.h - env.inset {
            bottom
        } else {
            (f32::from(bounds.top()) - height).max(work.y + env.inset)
        };
        menu.open(
            Face::Text,
            entries,
            (right - width, top),
            work,
            "",
            &env,
            window,
        );
        if let Some(at) = selected {
            menu.land(at);
        }
        drop(menu);
        self.panel.leave_tag_edit();
        self.sync_editor();
        self.choice_menu.origin = Some((self.panel.generation, index, hit));
        if let Some(hit) = hit {
            self.panel.hit = hit;
        } else {
            self.panel.focus_pane_row(index);
        }
        cx.notify();
        true
    }

    fn choice_env(&self) -> Env<'_> {
        Env {
            catalog: &self.panel.catalog,
            preset: "default",
            key_hints: false,
            typeface: &self.typeface,
            inset: self.panel.scale.of(4.),
        }
    }

    pub(super) fn choice_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let action = match key {
            "up" => "cursorUp",
            "down" => "cursorDown",
            "enter" | "return" | "kp_enter" | "space" => "open",
            "escape" => "escape",
            "home" | "end" => {
                let mut menu = self.choice_menu.menu.borrow_mut();
                let count = menu.card.as_ref().map_or(0, |card| card.entries.len());
                if count > 0 {
                    menu.land(if key == "home" { 0 } else { count - 1 });
                }
                cx.notify();
                return;
            }
            _ => return,
        };
        let outcome =
            self.choice_menu
                .menu
                .borrow_mut()
                .act(action, None, "", &self.choice_env(), window);
        self.answer_choice(outcome, cx);
    }

    fn answer_choice(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        match outcome {
            Outcome::Fire { action, .. } => {
                let origin = self.choice_menu.origin;
                self.choice_menu.close();
                if let Some((generation, index, hit)) = origin
                    && let Ok(at) = action.parse()
                    && self.shown_row(generation, index, hit).is_some()
                {
                    self.panel.press_shown(index, hit, Press::Pick(at));
                }
                self.flush(cx);
            }
            Outcome::Closed | Outcome::Refused(_) => self.choice_menu.close(),
            _ => {}
        }
        cx.notify();
    }

    fn choice_click(&mut self, x: f32, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let outcome =
            self.choice_menu
                .menu
                .borrow_mut()
                .click(x, y, None, "", &self.choice_env(), window);
        self.answer_choice(outcome, cx);
    }

    pub(super) fn sync_choice_menu(&mut self, window: &Window, cx: &gpui::App) {
        if let Some((generation, index, hit)) = self.choice_menu.origin
            && (self.choice_menu.menu.borrow().work != title_band::menu_work(window, cx)
                || self.shown_row(generation, index, hit).is_none())
        {
            self.choice_menu.close();
        }
    }

    pub(super) fn choice_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.choice_menu.origin?;
        let menu = self.choice_menu.menu.clone();
        let (work, owner) = (menu.borrow().work, cx.entity().downgrade());
        let menu = MenuElement::new(menu, px(self.panel.facts.corner)).with_accessible_click(
            move |x, y, window, cx| {
                let _ = owner.update(cx, |view, cx| view.choice_click(x, y, window, cx));
            },
        );
        let shield = div()
            .debug_selector(|| "settings-choice-menu".into())
            .occlude()
            .on_any_mouse_down(
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    if event.button == MouseButton::Left {
                        view.choice_click(
                            event.position.x.into(),
                            event.position.y.into(),
                            window,
                            cx,
                        );
                    } else {
                        view.answer_choice(Outcome::Closed, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(
                cx.listener(|view, event: &gpui::MouseMoveEvent, window, cx| {
                    let outcome = view.choice_menu.menu.borrow_mut().pointer_moved(
                        event.position.x.into(),
                        event.position.y.into(),
                        &view.choice_env(),
                        window,
                    );
                    view.answer_choice(outcome, cx);
                }),
            )
            .on_scroll(cx.listener(|view, event: &gpui::ScrollEvent, _, cx| {
                let outcome = view.choice_menu.menu.borrow_mut().scroll(event);
                view.answer_choice(outcome, cx);
                cx.stop_propagation();
            }));
        Some(
            deferred(title_band::menu_layer(work, shield, menu))
                .with_priority(usize::MAX)
                .into_any_element(),
        )
    }
}
