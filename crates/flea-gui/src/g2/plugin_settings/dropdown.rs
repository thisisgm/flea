//! A long plain choice opens Flea's shared menu card from its row: the saved option checked, the card's right edge
//! on the row's right rail, under the row or above it when the window has no room below.
use super::page::Card;
use super::seam::Effect;
use super::view::PluginsPane;
use crate::g2::context_menus::{
    element::MenuElement,
    lines::Env,
    menu::{Face, Menu, Outcome},
};
use crate::list::Typeface;
use flea::i18n::I18n;
use flea::ui_logic_context_menus::{fit::Rect, Entry, Text};
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{
    anchored, deferred, div, point, prelude::*, px, AnyElement, Context, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, Size, Window,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// How a choice row draws its options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// A one-line segment beside the label.
    Inline,
    /// The saved option and a chevron at the right rail; the options open in a menu.
    Menu,
    /// One strip of borderless color cells under the label line.
    Swatches,
}

/// Up to this many options without color dots keep the one-line segment.
pub(crate) const INLINE_CHIPS: usize = 4;

pub(crate) fn look(values: usize, swatches: &[Option<u32>]) -> Look {
    let colors = swatches.iter().take(values).flatten().count();
    if colors > 0 && values - colors <= 1 {
        Look::Swatches
    } else if values > INLINE_CHIPS {
        Look::Menu
    } else {
        Look::Inline
    }
}

/// The card's inset at the base text size, scaled with the face as the window's own menus scale it.
const INSET: f32 = 4.;
const BASE_TEXT: f32 = 12.;
const OPTION: &str = "option:";

// The catalog and face a card opened with, which its keys and pointer measure rows in.
type Shared = Rc<(Arc<I18n>, Typeface)>;

fn env(face: &Shared) -> Env<'_> {
    Env {
        catalog: &face.0,
        preset: "default",
        key_hints: false,
        typeface: &face.1,
        inset: (INSET * f32::from(face.1.base) / BASE_TEXT).round(),
    }
}

/// The menu a choice row opened: the shared card, and the row index and id it belongs to.
#[derive(Default)]
pub(crate) struct ChoiceMenu {
    pub(crate) menu: Rc<RefCell<Menu>>,
    open: Option<OpenChoice>,
}

struct OpenChoice {
    index: usize,
    id: String,
    labels: Vec<String>,
    values: Vec<String>,
    viewport: Size<Pixels>,
    face: Shared,
}

impl ChoiceMenu {
    /// The row whose menu shows now.
    pub(crate) fn row(&self) -> Option<usize> {
        self.open.as_ref().map(|open| open.index)
    }

    fn close(&mut self) {
        self.open = None;
        self.menu.borrow_mut().close();
    }

    pub(super) fn dismiss(&mut self) {
        self.open = None;
        *self.menu.borrow_mut() = Menu::default();
    }
}

impl PluginsPane {
    /// True while a choice menu holds the keys, Tab included.
    pub(crate) fn menu_shows(&self) -> bool {
        self.menu.row().is_some()
    }

    /// True when a click or Enter on this row opens its menu.
    pub(crate) fn opens_menu(&self, index: usize) -> bool {
        matches!(self.page.rows().get(index), Some(Row::Choice { values, swatches, available: true, .. })
            if look(values.len(), swatches) == Look::Menu)
    }

    pub(crate) fn menu_row_at(&self, position: Point<Pixels>) -> bool {
        self.page.rows().iter().enumerate().any(|(index, row)| {
            self.opens_menu(index)
                && self
                    .probe
                    .bounds(&format!("row:{}", row.id()))
                    .is_some_and(|bounds| bounds.contains(&position))
        })
    }

    /// Opens the row's menu with its saved option checked and under the keyboard cursor.
    pub(crate) fn open_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input_enabled || self.menu_shows() {
            return;
        }
        let Some(Row::Choice {
            id,
            values,
            labels,
            selected,
            ..
        }) = self.page.rows().get(index).cloned()
        else {
            return;
        };
        if !self.opens_menu(index) || !self.page.claim(index) {
            return;
        }
        let entries: Vec<Entry> = labels
            .iter()
            .zip(&values)
            .enumerate()
            .map(|(n, (label, value))| {
                let action = format!("{OPTION}{n}");
                let mut entry = Entry::leaf(action.clone(), Text::Data(label.clone()));
                entry.action = action.into();
                entry.check = Some(*value == selected);
                entry
            })
            .collect();
        let face: Shared = Rc::new((self.page.i18n.clone(), Typeface::for_window(window, cx)));
        let size = window.viewport_size();
        let work = Rect {
            x: 0.,
            y: 0.,
            w: size.width.into(),
            h: size.height.into(),
        };
        let row = self.probe.bounds(&format!("row:{id}"));
        let edge = self.probe.bounds(&format!("trigger:{index}"));
        let (right, top, bottom) = match (row, edge) {
            (Some(row), Some(edge)) => (edge.right().into(), row.top().into(), row.bottom().into()),
            _ => (work.w, 0., 0.),
        };
        let env = env(&face);
        let mut menu = self.menu.menu.borrow_mut();
        menu.open(
            Face::Text,
            entries.clone(),
            (right, bottom),
            work,
            "",
            &env,
            window,
        );
        // The card's right edge sits on the rail; it drops under the row, or rises above it when only that fits.
        let (w, h) = menu
            .card
            .as_ref()
            .map_or((0., 0.), |c| (c.frame.w, c.frame.h));
        let below = bottom + h <= work.h - env.inset;
        let y = if below || top - h < env.inset {
            bottom
        } else {
            top - h
        };
        menu.open(Face::Text, entries, (right - w, y), work, "", &env, window);
        if let Some(at) = values.iter().position(|value| *value == selected) {
            menu.land(at);
        }
        drop(menu);
        self.menu.open = Some(OpenChoice {
            index,
            id,
            labels,
            values,
            viewport: size,
            face,
        });
        cx.notify();
    }

    /// Close if the pane loses input or the card no longer matches its row or viewport.
    pub(super) fn settle_menu(&mut self, window: &Window) {
        if self.menu_shows() && !self.menu_is_live(window) {
            self.menu.dismiss();
        }
    }

    fn menu_is_live(&self, window: &Window) -> bool {
        let Some(open) = &self.menu.open else {
            return false;
        };
        self.input_enabled
            && open.viewport == window.viewport_size()
            && *self.page.card() == Card::None
            && self.opens_menu(open.index)
            && matches!(self.page.rows().get(open.index), Some(Row::Choice { id, values, labels, .. })
                if *id == open.id && *values == open.values && *labels == open.labels)
    }

    /// A key while the menu shows: Up and Down move, Home and End jump, a letter finds the next option that starts
    /// with it, Enter or Space picks and Escape closes. Every key stays with the menu.
    pub(crate) fn menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_menu(window);
        let Some(open) = &self.menu.open else {
            return;
        };
        let face = open.face.clone();
        let action = match key {
            "up" => "cursorUp",
            "down" => "cursorDown",
            "enter" | "space" => "open",
            "escape" => "escape",
            "home" | "end" => return self.menu_jump(key == "end", cx),
            text if text.chars().count() == 1 => return self.menu_letter(text, cx),
            _ => return,
        };
        let outcome = self
            .menu
            .menu
            .borrow_mut()
            .act(action, None, "", &env(&face), window);
        self.answer_menu(outcome, cx);
    }

    fn menu_jump(&mut self, end: bool, cx: &mut Context<Self>) {
        let mut menu = self.menu.menu.borrow_mut();
        let count = menu.card.as_ref().map_or(0, |card| card.entries.len());
        if count > 0 {
            menu.land(if end { count - 1 } else { 0 });
        }
        drop(menu);
        cx.notify();
    }

    // The next option after the cursor whose label starts with the letter, wrapping to the first.
    fn menu_letter(&mut self, text: &str, cx: &mut Context<Self>) {
        let typed = text.to_lowercase();
        let mut menu = self.menu.menu.borrow_mut();
        let Some(card) = menu.card.as_ref() else {
            return;
        };
        let count = card.entries.len();
        let from = card.cursor.map_or(0, |at| at + 1);
        let found = (0..count).map(|n| (from + n) % count).find(|&n| {
            matches!(&card.entries[n].label, Some(Text::Data(label)) if label.to_lowercase().starts_with(&typed))
        });
        if let Some(at) = found {
            menu.land(at);
        }
        drop(menu);
        cx.notify();
    }

    // A picked option is sent once, only when it changes the saved value; any close hands the keys back to the row.
    fn answer_menu(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        let row = self.menu.row();
        match outcome {
            Outcome::Fire { action, .. } => {
                self.menu.close();
                let option = action.strip_prefix(OPTION).and_then(|n| n.parse().ok());
                if let (Some(row), Some(option)) = (row, option) {
                    let unchanged = matches!(self.page.rows().get(row), Some(Row::Choice { values, selected, .. })
                        if values.get(option) == Some(selected));
                    if !unchanged {
                        self.page.pick_option(row, option, self.wire.as_ref());
                    }
                }
            }
            Outcome::Closed | Outcome::Refused(_) => self.menu.close(),
            Outcome::Redraw | Outcome::Nothing => {}
        }
        self.after(Effect::None, cx);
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

    pub(super) fn accessible_menu(&self, cx: &Context<Self>) -> MenuElement {
        let owner = cx.entity().downgrade();
        MenuElement::new(self.menu.menu.clone(), px(self.radius)).with_accessible_click(
            move |x, y, window, cx| {
                let _ = owner.update(cx, |pane, cx| pane.click_menu_at(x, y, window, cx));
            },
        )
    }

    /// The card over the whole window while it shows; a press picks an option or closes it.
    pub(super) fn menu_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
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

#[cfg(test)]
impl PluginsPane {
    /// The open card's option labels in order, and the option under the keyboard cursor.
    pub(crate) fn menu_state(&self) -> Option<(Vec<String>, Option<usize>)> {
        self.menu.row()?;
        let menu = self.menu.menu.borrow();
        let card = menu.card.as_ref()?;
        let labels = card
            .entries
            .iter()
            .map(|entry| match &entry.label {
                Some(Text::Data(label)) => label.clone(),
                _ => String::new(),
            })
            .collect();
        Some((labels, card.cursor))
    }

    /// The open card's frame in window pixels.
    pub(crate) fn menu_frame(&self) -> Option<Rect> {
        self.menu.menu.borrow().card.as_ref().map(|card| card.frame)
    }
}
