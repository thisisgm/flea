//! Flea's one motion switch, the only writer of gpui's reduce_motion: off for the Animations row, Hyprland or capture.
use flea::jsondoc::Json;
use gpui::{App, Global};

// The sources that turn motion off, each an index into Motion::off.
const STORED: usize = 0;
const HYPRLAND: usize = 1;
const CAPTURE: usize = 2;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Motion {
    /// One flag per source: the stored Animations row, Hyprland's animations:enabled, capture mode.
    off: [bool; 3],
    /// The flag last written to gpui, so the switch writes only a change.
    applied: bool,
}

impl Global for Motion {}

fn update(cx: &mut App, change: impl FnOnce(&mut Motion)) {
    let mut motion = cx.try_global::<Motion>().copied().unwrap_or_default();
    change(&mut motion);
    let wanted = motion.off.contains(&true);
    let changed = wanted != motion.applied;
    motion.applied = wanted;
    cx.set_global(motion);
    if changed {
        cx.set_reduce_motion(wanted);
    }
}

/// The stored Animations row, from the settings document; an absent row reads as on.
pub(crate) fn follow_settings(data: &Json, cx: &mut App) {
    let off = !flea::ui_logic_settings_pages::pages::animations_on(data, true);
    update(cx, |motion| motion.off[STORED] = off);
}

/// Hyprland's animations:enabled, as the compositor reader last answered it.
pub(crate) fn follow_hyprland(animations: bool, cx: &mut App) {
    update(cx, |motion| motion.off[HYPRLAND] = !animations);
}

/// Capture mode draws every surface at its end state.
pub(crate) fn hold_for_capture(cx: &mut App) {
    update(cx, |motion| motion.off[CAPTURE] = true);
}

/// Whether Hyprland's own switch is on, for the Settings row that states it.
pub(crate) fn hyprland_animates(cx: &App) -> bool {
    cx.try_global::<Motion>()
        .is_none_or(|motion| !motion.off[HYPRLAND])
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
