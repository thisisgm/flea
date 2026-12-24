//! A folder the backend cannot keep watched is walked again after every re-list, so one busy parent would keep it walking.
//! After a watched re-list its next walk waits in proportion to the last one, and the row keeps its figure meanwhile.
use super::{State, CAP};
use crate::{list::pane::Held, state::Shell};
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
    // Walks a re-list stopped since the last answer; the first is asked again at once.
    cuts: u32,
}

#[derive(Default)]
pub(crate) struct Rests {
    names: HashMap<String, Rest>,
    // The re-list on its way answers another program's change, not this window's own write, reload or navigation.
    watched: bool,
    asked: Option<Instant>,
    task: Option<Task<()>>,
}

/// The walk's own wall-clock milliseconds in a `dirsized` line; a line without them rests nothing.
pub(super) fn took(document: &Json) -> Duration {
    let ms = match document.get("ms") {
        Some(Json::Num(ms)) => ms.parse::<f64>().unwrap_or_default(),
        _ => 0.0,
    };
    Duration::try_from_secs_f64(ms / 1000.0).unwrap_or_default()
}

fn after(now: Instant, took: Duration) -> Instant {
    now + took.saturating_mul(FACTOR).min(LONGEST)
}

impl Rests {
    pub(crate) fn watched(&mut self) {
        self.watched = true;
    }

    pub(super) fn answered(&mut self, held: &Held, row: usize, took: Duration, now: Instant) {
        if let Some(row) = held.row(row) {
            let until = after(now, took);
            self.make_room(&row.name, now);
            self.names.insert(row.name.clone(), Rest { until, cuts: 0 });
        }
    }

    /// No more rests than answered sizes: ended ones leave first, then the one due soonest.
    fn make_room(&mut self, name: &str, now: Instant) {
        if self.names.len() < CAP || self.names.contains_key(name) {
            return;
        }
        self.names.retain(|_, rest| rest.until > now);
        if self.names.len() >= CAP {
            let soonest = self.names.iter().min_by_key(|(_, rest)| rest.until);
            if let Some(name) = soonest.map(|(name, _)| name.clone()) {
                self.names.remove(&name);
            }
        }
    }

    /// A re-list stops these rows' walks, so what they cost bought no answer.
    fn cut(&mut self, held: &Held, rows: &[usize], now: Instant) {
        let Some(asked) = self.asked else { return };
        let until = after(now, now.saturating_duration_since(asked));
        for row in rows.iter().filter_map(|row| held.row(*row)) {
            self.make_room(&row.name, now);
            let rest = self.names.entry(row.name.clone()).or_insert(Rest {
                until: now,
                cuts: 0,
            });
            rest.cuts += 1;
            if rest.cuts > 1 {
                rest.until = until;
            }
        }
    }

    /// Only a watched re-list keeps the rests, and only of folders whose own entry it found unchanged.
    pub(super) fn relisted(&mut self, same: bool, old: &Held, new: &Held) {
        self.task = None;
        if !std::mem::take(&mut self.watched) || !same {
            self.names.clear();
            return;
        }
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
    /// An in-place read stops the walks it finds running, so each counts what it spent.
    pub(super) fn cut(&mut self, backend: &crate::backend::Backend, now: Instant) {
        self.rests.cut(&self.held, &self.waiting, now);
        self.pause(backend);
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
                    if let Some(key) = host.and_then(|host| host.sizes.key.clone()) {
                        shell.ask_list_sizes(side, key, window, cx);
                    }
                })
            });
        })
    });
    ready
}

#[cfg(test)]
#[path = "sizes_rest_tests.rs"]
mod tests;
