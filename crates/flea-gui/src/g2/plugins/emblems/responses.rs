//! Response handling, cache eviction, bounded busy retry, and live invalidation filtering.
use super::{
    host_sync::{arm_slot_timer, dispatch_viewport},
    DirtyReason, EmblemService, FetchState, PluginSlot, Rerun,
};
use crate::g2::plugins::{file_icons, host::Response};
use flea::{
    jsondoc::Json,
    ui_logic_plugin_settings::emblems::{sanitize_response, validate_invalidation},
};
use gpui::App;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

const MAX_CACHE_ENTRIES: usize = 2048;
const BUSY_BASE_DELAY_MS: u64 = 60;
const MAX_BUSY_RETRIES: u8 = 4;

pub(crate) fn handle_response(response: &Response, cx: &mut App) {
    if response.request.get("op").and_then(Json::as_str) != Some("emblems") {
        let should_dispatch = cx.try_global::<EmblemService>().is_some_and(|service| {
            service
                .plugins
                .iter()
                .any(|s| matches!(s.state, FetchState::Dirty(_)) && s.retry_task.is_none())
        });
        if should_dispatch {
            cx.defer(|cx| dispatch_viewport(false, cx));
        }
        return;
    }
    let now = Instant::now();
    let (changed, schedule_immediate, arm_delay) = {
        let service = cx.default_global::<EmblemService>();
        let viewport_paths: HashSet<String> = service
            .windows
            .values()
            .flat_map(|w| w.last_viewport.iter().cloned())
            .collect();
        let Some(slot) = service.plugins.iter_mut().find(|s| s.id == response.plugin) else {
            return;
        };
        let prev = std::mem::replace(&mut slot.state, FetchState::Idle);
        let (requested_paths, rerun) = match prev {
            FetchState::InFlight {
                request_id,
                paths,
                rerun,
            } if request_id == response.id => (paths, rerun),
            other => {
                slot.state = other;
                return;
            }
        };
        let mut changed = false;
        let mut immediate = false;
        let mut arm_delay: Option<(String, Duration)> = None;
        if response.ok {
            slot.busy_retries = 0;
            let entries = sanitize_response(&response.message, &requested_paths);
            for path in &requested_paths {
                match entries.get(path) {
                    Some(&pair) => {
                        if slot.cache.get(path) != Some(&pair) {
                            slot.cache.insert(path.clone(), pair);
                            changed = true;
                        }
                    }
                    None => {
                        if slot.cache.remove(path).is_some() {
                            changed = true;
                        }
                    }
                }
            }
            if slot.cache.len() > MAX_CACHE_ENTRIES {
                slot.cache.retain(|path, _| {
                    requested_paths.contains(path) || viewport_paths.contains(path)
                });
            }
            (immediate, arm_delay) = finish_in_flight(slot, rerun, now);
        } else if response.code == "busy" || response.error == "plugin busy" {
            if slot.busy_retries < MAX_BUSY_RETRIES {
                let shift = u32::from(slot.busy_retries);
                slot.busy_retries += 1;
                let delay = Duration::from_millis(BUSY_BASE_DELAY_MS << shift);
                if rerun == Rerun::No {
                    let mut retry_batch: Vec<String> = requested_paths.into_iter().collect();
                    retry_batch.sort();
                    slot.pending_batches.push_front(retry_batch);
                } else {
                    slot.pending_batches.clear();
                }
                slot.state = FetchState::Dirty(DirtyReason::BusyRetry);
                arm_delay = Some((slot.id.clone(), delay));
            } else {
                slot.pending_batches.clear();
                slot.state = FetchState::Idle;
            }
        } else {
            slot.busy_retries = 0;
            slot.pending_batches.clear();
            if !slot.cache.is_empty() {
                slot.cache.clear();
                changed = true;
            }
            (immediate, arm_delay) = finish_in_flight(slot, rerun, now);
        }
        (changed, immediate, arm_delay)
    };
    if changed {
        file_icons::notify_owners(cx);
    }
    if let Some((id, delay)) = arm_delay {
        arm_slot_timer(&id, delay, cx);
    } else if schedule_immediate {
        cx.defer(|cx| dispatch_viewport(false, cx));
    }
}

fn finish_in_flight(
    slot: &mut PluginSlot,
    rerun: Rerun,
    now: Instant,
) -> (bool, Option<(String, Duration)>) {
    match rerun {
        Rerun::No => {
            if !slot.pending_batches.is_empty() {
                slot.state = FetchState::Dirty(DirtyReason::BatchContinue);
                (true, None)
            } else {
                slot.state = FetchState::Idle;
                (false, None)
            }
        }
        Rerun::Viewport => {
            slot.pending_batches.clear();
            slot.state = FetchState::Dirty(DirtyReason::Immediate);
            (true, None)
        }
        Rerun::Invalidated => {
            slot.state = FetchState::Dirty(DirtyReason::Invalidated);
            if let Some(until) = slot.next_invalidation_at
                && until > now
            {
                (
                    false,
                    Some((slot.id.clone(), until.saturating_duration_since(now))),
                )
            } else {
                (true, None)
            }
        }
    }
}

pub(crate) fn receive_event(doc: &Json, cx: &mut App) -> bool {
    if doc.get("t").and_then(Json::as_str) != Some("pluginevent") {
        return false;
    }
    if let Some(plugin) = doc.get("plugin").and_then(Json::as_str) {
        let message = doc.get("message").cloned().unwrap_or(Json::Null);
        if message.get("op").and_then(Json::as_str) == Some("stopped") {
            handle_stopped(plugin, cx);
        } else {
            handle_invalidation(plugin, &message, cx);
        }
    }
    true
}

fn handle_stopped(plugin: &str, cx: &mut App) {
    let changed = {
        let Some(service) = cx.try_global::<EmblemService>() else {
            return;
        };
        if !service.plugins.iter().any(|s| s.id == plugin) {
            return;
        }
        let service = cx.default_global::<EmblemService>();
        let before = service.plugins.len();
        service.plugins.retain(|slot| slot.id != plugin);
        service.plugins.len() != before
    };
    if changed {
        file_icons::notify_owners(cx);
    }
}

pub(crate) fn handle_invalidation(plugin: &str, message: &Json, cx: &mut App) {
    let Ok(paths) = validate_invalidation(message) else {
        return;
    };
    let now = Instant::now();
    let (dispatch_now, arm_delay) = {
        let Some(service) = cx.try_global::<EmblemService>() else {
            return;
        };
        if service.plugins.is_empty() {
            return;
        }
        let service = cx.default_global::<EmblemService>();
        let viewport_paths: HashSet<&str> = service
            .windows
            .values()
            .flat_map(|w| w.last_viewport.iter().map(String::as_str))
            .collect();
        let Some(slot) = service.plugins.iter_mut().find(|s| s.id == plugin) else {
            return;
        };
        let relevant = match paths {
            None => {
                // Keep visible viewport badges until the fresh reply lands (no flicker), drop stale off-viewport entries.
                slot.cache
                    .retain(|path, _| viewport_paths.contains(path.as_str()));
                !viewport_paths.is_empty()
            }
            Some(list) => {
                let mut hits_viewport = false;
                for path in list {
                    if viewport_paths.contains(path.as_str()) {
                        hits_viewport = true;
                    } else {
                        slot.cache.remove(&path);
                    }
                }
                hits_viewport
            }
        };
        if !relevant {
            return;
        }
        match &mut slot.state {
            FetchState::InFlight { rerun, .. } => {
                *rerun = rerun.merge(Rerun::Invalidated);
                (false, None)
            }
            state => {
                *state = FetchState::Dirty(DirtyReason::Invalidated);
                if slot.retry_task.is_some() {
                    (false, None)
                } else if let Some(until) = slot.next_invalidation_at
                    && until > now
                {
                    (
                        false,
                        Some((slot.id.clone(), until.saturating_duration_since(now))),
                    )
                } else {
                    (true, None)
                }
            }
        }
    };
    if let Some((id, delay)) = arm_delay {
        arm_slot_timer(&id, delay, cx);
    } else if dispatch_now {
        cx.defer(|cx| dispatch_viewport(false, cx));
    }
}
