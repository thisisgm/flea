//! The Plugins pane's scroll: the wheel and the cursor's keys over rows measured in the latest frame.
use super::page::Card;
use super::view::PluginsPane;
use crate::g2::settings_pages::wheel::travel;
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{Bounds, Context, Pixels, ScrollEvent, Window};

impl PluginsPane {
    /// How far the rows can scroll, from the latest frame's boxes.
    pub(super) fn most(&self) -> f32 {
        match (self.probe.bounds("pane"), self.probe.bounds("rows")) {
            (Some(pane), Some(rows)) => f32::from(rows.size.height - pane.size.height).max(0.),
            _ => 0.,
        }
    }

    /// Before a frame: rows that shrank since the last frame pull the scroll back before its boxes are cleared.
    pub(super) fn laid_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll = self.scroll.min(self.most());
        self.probe.clear();
        let pending = self.pending_reveal;
        // Rows that shrink or grow in this frame are measured only after prepaint.
        if self.scroll > 0. || pending.is_some() {
            cx.on_next_frame(window, move |pane, _, cx| {
                let mut changed = pane.scroll > pane.most();
                if pending.is_some() && pane.follow_cursor && pane.pending_reveal == pending {
                    pane.pending_reveal = None;
                    if pane.page.cursor() == pending {
                        let before = pane.scroll;
                        pane.reveal();
                        if (pane.scroll - before).abs() > 0.5 {
                            changed = true;
                        }
                    }
                }
                if changed {
                    cx.notify();
                }
            });
        }
    }

    /// After a key: a page opened or closed starts at its top, and a cursor move keeps its row in view.
    pub(super) fn keyed(&mut self, title: &str) {
        self.pending_reveal = None;
        self.follow_cursor = true;
        if self.page.title() != title {
            self.scroll = 0.;
        } else {
            self.reveal();
        }
    }

    /// The cursor row's picked option, so a listing that changes it can reveal its chip.
    pub(super) fn picked(&self) -> Option<(usize, String)> {
        let at = self.page.cursor()?;
        match self.page.rows().get(at)? {
            Row::Choice { selected, .. } => Some((at, selected.clone())),
            _ => None,
        }
    }

    /// After a listing: keep the cursor row's chip or menu pick in view only while keyboard/pick intent owns scroll.
    pub(super) fn received(&mut self, before: Option<(usize, String)>) {
        if self.follow_cursor && self.picked() != before {
            self.reveal();
            self.pending_reveal = self.page.cursor();
        }
    }

    // The picked chip of a choice at `at`, as the latest frame laid it out.
    fn picked_chip(&self, at: usize) -> Option<Bounds<Pixels>> {
        let Some(Row::Choice {
            values, selected, ..
        }) = self.page.rows().get(at)
        else {
            return None;
        };
        let n = values.iter().position(|v| v == selected)?;
        self.probe.bounds(&format!("chip:{at}:{n}"))
    }

    // The picked chip, or the stacked menu's selection and chevron area, as the latest frame laid it out.
    fn picked_target(&self, at: usize) -> Option<Bounds<Pixels>> {
        if let Some(chip) = self.picked_chip(at) {
            return Some(chip);
        }
        let value = self.probe.bounds(&format!("value:{at}"));
        let trigger = self.probe.bounds(&format!("trigger:{at}"));
        match (value, trigger) {
            (Some(v), Some(t)) => Some(v.union(&t)),
            (Some(b), None) | (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// The scroll after a key moves the cursor: up to its row, or down until the row clears the pane's foot.
    /// A row taller than the pane keeps its picked chip or menu trigger in view instead, with the label line when both fit.
    fn reveal(&mut self) {
        let at = self.page.cursor();
        let row = at.and_then(|at| self.page.rows().get(at));
        let drawn = row.and_then(|row| self.probe.bounds(&format!("row:{}", row.id())));
        if let (Some(row), Some(rows), Some(pane)) =
            (drawn, self.probe.bounds("rows"), self.probe.bounds("pane"))
        {
            let mut top = f32::from(row.top() - rows.top());
            let mut bottom = top + f32::from(row.size.height);
            let inset = self
                .scale()
                .of(crate::g2::settings_pages::geometry::PANE_FOOT);
            let viewport = (f32::from(pane.size.height) - inset).max(0.);
            if bottom - top > viewport {
                let target = at.and_then(|at| self.picked_target(at));
                let (chip_top, chip_bottom) = target.map_or((top, top + viewport), |chip| {
                    let chip_top = f32::from(chip.top() - rows.top());
                    (chip_top, chip_top + f32::from(chip.size.height))
                });
                if chip_bottom - top > viewport {
                    top = chip_top;
                }
                bottom = chip_bottom;
            }
            if top < self.scroll {
                self.scroll = top;
            } else if bottom > self.scroll + viewport {
                self.scroll = bottom - viewport;
            }
        }
        self.scroll = self.scroll.clamp(0., self.most());
    }

    /// A wheel or touchpad turn over the rows; a card over them keeps it.
    pub(super) fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if *self.page.card() != Card::None {
            return;
        }
        self.pending_reveal = None;
        self.follow_cursor = false;
        let viewport = self
            .probe
            .bounds("pane")
            .map_or(0., |bounds| bounds.size.height.into());
        self.scroll = (self.scroll + travel(event.delta, viewport)).clamp(0., self.most());
        cx.notify();
    }
}
