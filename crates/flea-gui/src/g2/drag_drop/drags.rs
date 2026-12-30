//! Shared drag state retains VF3, wide paths and captured flock ownership.
use super::*;

/// Each window's live lift and router registration, held beside the Shell rather than in it.
#[derive(Default)]
pub struct Drags {
    pub(super) lifts: HashMap<u64, Lift>,
    /// Source windows whose live lift currently has the pointer outside that window.
    pub(super) away: std::collections::HashSet<u64>,
    /// The pointer move that hands a drag to the platform is under way; it is no position of the pointer.
    pub(super) handing_over: bool,
    pub(super) clients: HashMap<u64, Registration>,
    /// Each window's current lift, shared with its file client.
    pub(super) held: HashMap<u64, Held>,
    pub(super) serial: u64,
    pub(super) flocks: HashMap<u64, gpui::Entity<Flock>>,
    pub(super) said: HashMap<u64, String>,
    /// The rail row each window's held drag rests on.
    pub(super) aims: HashMap<u64, rail_drop::Aim>,
    pub(super) rests: HashMap<u64, spring::Rest>,
    pub(super) hovers: HashMap<u64, Rc<std::cell::RefCell<Option<Arrived>>>>,
    pub(super) cue: Option<(u64, feedback::Cue)>,
    pub(super) cue_lines: std::collections::HashSet<u64>,
    pub(super) asks: HashMap<(u64, usize), wide::Ask>,
    pub(super) waiting: HashMap<(u64, usize), wide::Waiting>,
}

impl Drags {
    /// Whether the pointer move under way only hands a drag to the platform, so no press, hover or aim may follow it.
    pub(crate) fn hands_over(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|drags| drags.handing_over)
    }

    pub(super) fn put(&mut self, key: u64, lift: Lift) {
        *self.held.entry(key).or_default().borrow_mut() = Some(super::super::files::Holding {
            tag: lift.marker.instance.clone(),
            serial: lift.serial,
            handed: false,
        });
        self.away.remove(&key);
        self.lifts.insert(key, lift);
    }

    /// Drops this window's outgoing lift state without disturbing any cached incoming hover.
    pub(super) fn take_lift(&mut self, key: u64) -> Option<Lift> {
        if let Some(held) = self.held.get(&key) {
            *held.borrow_mut() = None;
        }
        self.away.remove(&key);
        self.flocks.remove(&key);
        self.lifts.remove(&key)
    }

    /// Retires this window's outgoing lift when its serial matches, leaving any newer lift or incoming hover intact.
    pub(super) fn retire_lift(&mut self, key: u64, serial: u64) -> Option<Lift> {
        if self
            .lifts
            .get(&key)
            .is_none_or(|lift| lift.serial != serial)
        {
            return None;
        }
        self.take_lift(key)
    }

    pub(super) fn take(&mut self, key: u64) -> Option<Lift> {
        self.forget_hover(key);
        self.take_lift(key)
    }

    /// Whether this window's lift went to the platform once its paths came, and its release may still reach Flea.
    pub(super) fn handed(&self, key: u64) -> bool {
        let held = self.held.get(&key).map(|held| held.borrow());
        held.is_some_and(|held| held.as_ref().is_some_and(|held| held.handed))
    }

    pub(super) fn set_handed(&mut self, key: u64, handed: bool) {
        if let Some(held) = self.held.get(&key)
            && let Some(held) = held.borrow_mut().as_mut()
        {
            held.handed = handed;
        }
    }

    /// The list a drag offered over this window goes with the drag; it can be tens of megabytes.
    pub(super) fn forget_hover(&mut self, key: u64) {
        if let Some(hover) = self.hovers.get(&key) {
            *hover.borrow_mut() = None;
        }
    }

    /// Whether this window's live lift is owed its paths by the backend.
    pub(super) fn awaits_paths(&self, key: u64) -> bool {
        self.lifts.get(&key).is_some_and(|lift| {
            let ask = self.asks.get(&(key, lift.side));
            ask.is_some_and(|ask| ask.serial == lift.serial)
        })
    }

    pub(super) fn mark_away(&mut self, key: u64) -> bool {
        self.lifts.contains_key(&key) && self.away.insert(key)
    }

    pub(super) fn mark_other_lifts_away(&mut self, active: u64) -> bool {
        let mut changed = false;
        for &key in self.lifts.keys() {
            if key != active && self.away.insert(key) {
                changed = true;
            }
        }
        changed
    }

    pub(super) fn clear_away(&mut self, key: u64) {
        self.away.remove(&key);
    }

    pub(super) fn lift_away(&self, key: u64) -> bool {
        self.away.contains(&key)
    }
}

impl Global for Drags {}
