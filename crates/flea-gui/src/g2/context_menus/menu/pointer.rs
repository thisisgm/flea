//! Pointer previews never take the keyboard cursor. A press chooses the row under the pointer.
use super::super::lines::Env;
use super::{Card, Menu, Outcome};
use flea::ui_logic_context_menus::{fit, Entry};
use gpui::{App, Window};

impl Menu {
    /// A pointer move over an open menu: with Highlight on hover off the cursor and the flyouts stay where the keys left them.
    pub fn pointer_moved(
        &mut self,
        x: f32,
        y: f32,
        env: &Env,
        window: &Window,
        cx: &App,
    ) -> Outcome {
        if crate::list::hover_wash::HoverWash::on(cx) {
            self.hover(x, y, env, window)
        } else {
            self.clear_hover()
        }
    }

    fn clear_hover(&mut self) -> Outcome {
        let mut changed = self
            .card
            .as_mut()
            .and_then(|card| card.hovered.take())
            .is_some();
        if let Some(flyout) = &mut self.flyout {
            changed |= flyout.card.hovered.take().is_some();
            if flyout.preview {
                self.retire_flyout();
                changed = true;
            }
        }
        if changed {
            Outcome::Redraw
        } else {
            Outcome::Nothing
        }
    }

    pub fn hover(&mut self, x: f32, y: f32, env: &Env, window: &Window) -> Outcome {
        let Some(card) = &mut self.card else {
            return Outcome::Nothing;
        };
        if let Some(flyout) = &mut self.flyout {
            if flyout.card.contains(x, y) {
                let leaf = flyout.card.row_at(x, y);
                // Keep the preview's parent lit across the seam.
                let cleared = !flyout.preview && card.hovered.take().is_some();
                if flyout.card.hovered == leaf && !cleared {
                    return Outcome::Nothing;
                }
                flyout.card.hovered = leaf;
                return Outcome::Redraw;
            }
        }
        let Some(row) = card.row_at(x, y) else {
            return self.clear_hover();
        };
        let left_leaf = self
            .flyout
            .as_mut()
            .and_then(|f| f.card.hovered.take())
            .is_some();
        if card.hovered == Some(row) && !left_leaf {
            return Outcome::Nothing;
        }
        card.hovered = Some(row);
        // An explicitly opened flyout keeps its keys even over another parent.
        if self
            .flyout
            .as_ref()
            .is_some_and(|f| !f.preview || f.parent == Some(row))
        {
            return Outcome::Redraw;
        }
        self.retire_flyout();
        self.open_row(row, true, env, window);
        Outcome::Redraw
    }

    // A deliberate click or wheel step in a preview enters that flyout.
    fn enter_preview(&mut self) {
        if let Some(flyout) = self.flyout.as_mut().filter(|f| f.preview) {
            flyout.preview = false;
            flyout.card.cursor = Card::first(&flyout.card.entries);
            if let Some(card) = &mut self.card {
                card.cursor = flyout.parent;
                card.hovered = None;
            }
        }
    }

    /// A press: a row chooses, the ground outside both cards closes the menu.
    pub fn click(
        &mut self,
        x: f32,
        y: f32,
        live: Option<&[Entry]>,
        identity_now: &str,
        env: &Env,
        window: &Window,
    ) -> Outcome {
        let Some((in_flyout, card)) = self.card_under(x, y) else {
            return self.close();
        };
        let Some(row) = card.row_at(x, y) else {
            return Outcome::Nothing;
        };
        card.hovered = None;
        if in_flyout {
            let leaf = card.entries[row].id.to_string();
            self.enter_preview();
            if let Some(flyout) = &mut self.flyout {
                flyout.card.cursor = Some(row);
            }
            return self.choose_leaf(&leaf, live, identity_now);
        }
        card.cursor = Some(row);
        self.retire_flyout();
        self.choose(live, identity_now, env, window)
    }

    /// Raw wheel angle units over the card under the pointer, folded into whole rows that card's cursor steps.
    pub fn wheel(&mut self, x: f32, y: f32, units: i32) -> Outcome {
        let Some((in_flyout, card)) = self.card_under(x, y) else {
            return Outcome::Nothing;
        };
        let (steps, rest) = fit::notch_steps(card.notch, units);
        card.notch = rest;
        self.walk(in_flyout, steps)
    }

    /// Touchpad pixels over the card under the pointer, one row per row height; a gesture's start drops the last swipe's leftover.
    pub fn touchpad(&mut self, x: f32, y: f32, pixels: f32, begin: bool) -> Outcome {
        let Some((in_flyout, card)) = self.card_under(x, y) else {
            return Outcome::Nothing;
        };
        let (steps, rest) = fit::touch_steps(
            if begin { 0. } else { card.touch },
            pixels,
            card.built.metrics.row as f32,
        );
        card.touch = rest;
        self.walk(in_flyout, steps)
    }

    // The flyout or the menu card under the pointer; over the ground outside both the wheel is swallowed.
    fn card_under(&mut self, x: f32, y: f32) -> Option<(bool, &mut Card)> {
        if self.flyout.as_ref().is_some_and(|f| f.card.contains(x, y)) {
            return self.flyout.as_mut().map(|f| (true, &mut f.card));
        }
        self.card
            .as_mut()
            .filter(|c| c.contains(x, y))
            .map(|c| (false, c))
    }

    // A step over the flyout moves its cursor; one over the menu closes the flyout first, as v0.3.12 stepMain() does.
    fn walk(&mut self, in_flyout: bool, steps: i32) -> Outcome {
        if steps == 0 {
            return Outcome::Nothing;
        }
        if in_flyout {
            self.enter_preview();
        }
        for _ in 0..steps.unsigned_abs() {
            let _ = self.step(in_flyout, steps.signum() as isize);
        }
        Outcome::Redraw
    }
}

#[cfg(test)]
#[path = "pointer_tests.rs"]
mod tests;
