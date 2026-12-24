//! A folder the backend cannot keep watched is walked again after every re-list, so one busy parent would keep it walking.
//! After a watched re-list its next walk waits in proportion to the last one, and the row keeps its figure meanwhile.
use super::{State, CAP};
use crate::{list::pane::Held, pane::Pane, state::Shell};
use flea::{jsondoc::Json, protocol::RowFacts};
use gpui::{Context, Task, Window};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

// A walk is at most one part in fifty of the time, and a figure is never held longer than a minute.
pub(super) const FACTOR: u32 = 50;
pub(super) const LONGEST: Duration = Duration::from_secs(60);

struct Rest {
    until: Instant,
    // Walks a watched re-list stopped since the last answer; the first is asked again at once.
    cuts: u32,
    // When this entry was last written, so a full table drops its oldest.
    at: Instant,
}

#[derive(Default)]
pub(super) struct Rests {
    names: HashMap<String, Rest>,
    // The pane's own_landings the names were kept under; any newer one ends every rest.
    landings: usize,
    asked: Option<Instant>,
    pub(super) task: Option<Task<()>>,
}

/// The walk's own wall-clock milliseconds in a `dirsized` line; a line without a positive time rests nothing.
pub(super) fn took(document: &Json) -> Duration {
    let ms = match document.get("ms") {
        Some(Json::Num(ms)) => ms.parse::<f64>().unwrap_or_default(),
        _ => 0.0,
    };
    if ms > 0.0 {
        Duration::from_secs_f64((ms / 1000.0).min(LONGEST.as_secs_f64()))
    } else {
        Duration::ZERO
    }
}

fn after(now: Instant, took: Duration) -> Instant {
    now + took.saturating_mul(FACTOR).min(LONGEST)
}

impl Rests {
    pub(super) fn clear(&mut self, landings: usize) {
        *self = Self {
            landings,
            ..Default::default()
        };
    }

    pub(super) fn answered(&mut self, held: &Held, row: usize, took: Duration, now: Instant) {
        let Some(row) = held.row(row) else { return };
        self.names
            .retain(|_, rest| rest.until > now || rest.cuts > 0);
        // An answer the backend still held cost no walk, so there is nothing to rest.
        if took.is_zero() {
            self.names.remove(&row.name);
        } else {
            self.write(&row.name, after(now, took), 0, now);
        }
    }

    fn write(&mut self, name: &str, until: Instant, cuts: u32, at: Instant) {
        self.names.insert(name.to_owned(), Rest { until, cuts, at });
        while self.names.len() > CAP {
            let oldest = self.names.iter().min_by_key(|(_, rest)| rest.at);
            let Some(oldest) = oldest.map(|(name, _)| name.clone()) else {
                return;
            };
            self.names.remove(&oldest);
        }
    }

    /// A re-list stops these rows' walks, so what they cost bought no answer.
    fn cut(&mut self, held: &Held, rows: &[usize], now: Instant) {
        let Some(asked) = self.asked else { return };
        let rested = after(now, now.saturating_duration_since(asked));
        for row in rows.iter().filter_map(|row| held.row(*row)) {
            let cuts = self.names.get(&row.name).map_or(0, |rest| rest.cuts) + 1;
            let until = if cuts > 1 { rested } else { now };
            self.write(&row.name, until, cuts, now);
        }
    }

    /// A watched re-list keeps the rests only of folders whose own entry it found unchanged.
    fn keep(&mut self, old: &Held, new: &Held) {
        if self.names.is_empty() {
            return;
        }
        let facts = |rows: &[RowFacts]| -> HashMap<String, (i64, Option<String>)> {
            rows.iter()
                .filter(|row| self.names.contains_key(&row.name))
                .map(|row| (row.name.clone(), (row.mtime, row.source.clone())))
                .collect()
        };
        let (old, new) = (facts(&old.rows), facts(&new.rows));
        self.names
            .retain(|name, _| old.get(name).is_some_and(|was| new.get(name) == Some(was)));
    }

    /// A row that lost its figure off screen walks at once, unless re-lists keep stopping that walk.
    fn until(&self, name: &str, drawn: bool, now: Instant) -> Option<Instant> {
        self.names
            .get(name)
            .filter(|rest| drawn || rest.cuts > 1)
            .map(|rest| rest.until)
            .filter(|until| *until > now)
    }
}

impl State {
    /// An in-place read stops the walks it finds running; only a watched one counts what each spent.
    pub(super) fn cut(&mut self, backend: &crate::backend::Backend, watched: bool, now: Instant) {
        if watched {
            self.rests.cut(&self.held, &self.waiting, now);
        }
        self.pause(backend);
    }

    /// The pane's rows are a newer listing's: only watched landings alone, in this same folder, leave the rests standing.
    pub(super) fn relisted(&mut self, pane: &Pane, path: &str, now: Instant) {
        let landings = pane.swap.own_landings;
        if self.rests.landings != landings || self.path != path {
            self.rests = Rests {
                landings,
                ..Default::default()
            };
            return;
        }
        // The listing can land before any frame sees the pane busy, and then its walks are stopped here.
        self.rests.cut(&self.held, &self.waiting, now);
        self.rests.keep(&self.held, &pane.held);
    }
}

/// The rows whose walk may start now; the ask runs again once the first resting one is due.
pub(super) fn ready(
    sizes: &mut State,
    rows: Vec<usize>,
    side: usize,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Vec<usize> {
    let now = cx.background_executor().now();
    let mut next: Option<Instant> = None;
    let held = &sizes.held;
    let rests = &sizes.rests;
    let ready: Vec<_> = rows
        .into_iter()
        .filter(|row| {
            let drawn = sizes.sizes.size_for(*row).is_some();
            let facts = held.row(*row);
            let until = facts.and_then(|facts| rests.until(&facts.name, drawn, now));
            next = next.into_iter().chain(until).min();
            until.is_none()
        })
        .collect();
    if !ready.is_empty() {
        sizes.rests.asked = Some(now);
    }
    sizes.rests.task = next.map(|next| {
        let wait = next.saturating_duration_since(now);
        cx.spawn_in(window, async move |shell, cx| {
            cx.background_executor().timer(wait).await;
            let _ = cx.update(|window, cx| {
                shell.update(cx, |shell, cx| {
                    let host = shell.panes[side].as_ref();
                    // A scroll still settling asks for itself, and that ask arms this wait again.
                    let settled = host.filter(|host| host.sizes.task.is_none());
                    if let Some(key) = settled.and_then(|host| host.sizes.key.clone()) {
                        shell.ask_list_sizes(side, key, window, cx);
                    }
                })
            });
        })
    });
    ready
}

impl Shell {
    /// A write on one pane can touch a tree shown in the other pane, so its folder sizes walk at once.
    pub(crate) fn end_other_pane_rests(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let other = 1 - side;
        let Some(host) = self.panes.get_mut(other).and_then(Option::as_mut) else {
            return;
        };
        let woke = host.sizes.rests.task.is_some();
        host.pane.swap.own();
        host.pane.swap.own_landings += 1;
        let landings = host.pane.swap.own_landings;
        host.sizes.rests.clear(landings);
        let key = (woke && host.sizes.task.is_none())
            .then(|| host.sizes.key.clone())
            .flatten();
        if let Some(key) = key {
            self.ask_list_sizes(other, key, window, cx);
        }
    }
}

#[cfg(test)]
#[path = "sizes_rest_tests.rs"]
mod tests;
