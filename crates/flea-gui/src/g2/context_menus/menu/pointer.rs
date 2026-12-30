//! The pointer moves the shared menu cursor. A press chooses the row under the pointer.
use super::super::lines::Env;
use super::{Card, Menu, Outcome};
use crate::input::PLATFORM_SCROLL_GAIN;
use flea::ui_logic_context_menus::{fit, Entry};
use gpui::{MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent, TouchPhase, Window};

impl Menu {
    /// Follow live rows, keeping the last keyboard target over padding, disabled rows and ground.
    pub fn pointer_moved(&mut self, x: f32, y: f32, env: &Env, window: &Window) -> Outcome {
        self.last_pointer = Some((x, y));
        let (in_flyout, card) = match (&mut self.flyout, &mut self.card) {
            (Some(flyout), main) if flyout.card.contains(x, y) => {
                if let Some(main) = main {
                    main.pointer_row = None;
                }
                (true, Some(&mut flyout.card))
            }
            (flyout, main) => {
                if let Some(flyout) = flyout {
                    flyout.card.pointer_row = None;
                }
                (false, main.as_mut())
            }
        };
        let Some(card) = card else {
            return Outcome::Nothing;
        };
        if !in_flyout && !card.contains(x, y) {
            card.pointer_row = None;
            if self.flyout.as_ref().is_some_and(|flyout| flyout.preview) {
                self.retire_flyout();
                return Outcome::Redraw;
            }
            return Outcome::Nothing;
        }
        let row = card.row_at(x, y);
        if card.pointer_row == row {
            return Outcome::Nothing;
        }
        card.pointer_row = row;
        let Some(row) = row else {
            return Outcome::Nothing;
        };
        let moved = card.cursor.replace(row) != Some(row);
        if in_flyout {
            if let Some(flyout) = &mut self.flyout {
                let entered = flyout.preview;
                flyout.preview = false;
                if entered || moved {
                    return Outcome::Redraw;
                }
            }
            return Outcome::Nothing;
        }
        if let Some(flyout) = self.flyout.as_mut().filter(|f| f.parent == Some(row)) {
            if !flyout.preview {
                flyout.preview = true;
                flyout.card.cursor = None;
                return Outcome::Redraw;
            }
            return if moved {
                Outcome::Redraw
            } else {
                Outcome::Nothing
            };
        }
        let retired = self.flyout.is_some();
        self.retire_flyout();
        let opened = self.open_row(row, true, env, window);
        if moved || retired {
            Outcome::Redraw
        } else {
            opened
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
        card.cursor = Some(row);
        if in_flyout {
            let leaf = card.entries[row].id.to_string();
            if let Some(flyout) = &mut self.flyout {
                flyout.preview = false;
            }
            return self.choose_leaf(&leaf, live, identity_now, window);
        }
        self.retire_flyout();
        self.choose(live, identity_now, env, window)
    }

    /// Any press: only the left button chooses; another button closes the menu without running the row under it.
    pub fn press(
        &mut self,
        event: &MouseDownEvent,
        live: Option<&[Entry]>,
        identity_now: &str,
        env: &Env,
        window: &Window,
    ) -> Outcome {
        if event.button != MouseButton::Left {
            return self.close();
        }
        let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
        self.click(x, y, live, identity_now, env, window)
    }

    /// A platform scroll event with its gain taken off, so one notch down steps one row down.
    pub fn scroll(&mut self, event: &ScrollEvent) -> Outcome {
        let (x, y) = (f32::from(event.position.x), f32::from(event.position.y));
        match event.delta {
            ScrollDelta::Lines(lines) => {
                self.wheel(x, y, (lines.y * 120. / PLATFORM_SCROLL_GAIN).round() as i32)
            }
            ScrollDelta::Pages(pages) => {
                let Some((in_flyout, card)) = self.card_under(x, y) else {
                    return Outcome::Nothing;
                };
                let page = (card.view_h / card.built.metrics.row.max(1)).max(1) as f32;
                let steps = (-pages.y * page).round() as i32;
                let limit = i32::try_from(card.entries.len()).unwrap_or(i32::MAX);
                self.walk(in_flyout, steps.clamp(-limit, limit))
            }
            ScrollDelta::Pixels(pixels) => self.touchpad(
                x,
                y,
                f32::from(pixels.y) / PLATFORM_SCROLL_GAIN,
                event.touch_phase == TouchPhase::Started,
            ),
        }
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
            let _ = self.enter_preview();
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

#[cfg(test)]
#[path = "pointer_trim_tests.rs"]
mod trim_tests;

#[cfg(test)]
#[path = "pointer_press_tests.rs"]
mod press_tests;
